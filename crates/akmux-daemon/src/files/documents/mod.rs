//! Pure-Rust document preview extraction for common non-plain-text formats (`#3`, `#13`):
//! - Office Open XML (`.docx`, `.xlsx`, `.pptx`) and OpenDocument (`.odt`) via zero-dep ZIP + `flate2` XML extraction
//! - PDF (`.pdf`) via lightweight text/object stream extraction (`FlateDecode` + `Tj`/`TJ` operators)
//! - HTML (`.html`, `.htm`, `.xhtml`) via tag-stripping structured text/Markdown preview

mod office_sheets;
mod pdf_html;
mod visual;
mod visual_win;
mod zip_office;

pub(crate) use visual::render_visual_document_pages;

const MAX_EXTRACTED_CHARS: usize = 200_000;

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

/// Extracts a readable Markdown preview for supported document formats.
/// Returns `Some((markdown, line_count))` on success, or `None` if format is unsupported.
pub(crate) fn extract_document_preview(format: &str, bytes: &[u8]) -> Option<(String, u32)>
{
    let md = match format {
        "docx" => zip_office::extract_docx(bytes)?,
        "xlsx" => office_sheets::extract_xlsx(bytes)?,
        "pptx" => office_sheets::extract_pptx(bytes)?,
        "odt" => zip_office::extract_odt(bytes)?,
        "pdf" => pdf_html::extract_pdf(bytes),
        "html" => pdf_html::extract_html(bytes),
        "doc" | "xls" | "ppt" | "ods" | "odp" | "rtf" => format!(
            "*(Legacy/Office `{}` document — install LibreOffice, WPS, or MS Office for high-fidelity page preview, or click Open to view externally.)*",
            format.to_ascii_uppercase()
        ),
        _ => return None,
    };
    let clipped = truncate_chars(&md, MAX_EXTRACTED_CHARS);
    let lines = clipped.lines().count().max(usize::from(!clipped.is_empty())) as u32;
    Some((clipped, lines))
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

#[cfg(test)]
mod tests
{
    use super::*;

    /// Builds a minimal valid Stored-mode ZIP archive in memory for unit-testing DOCX/XLSX extractors.
    fn build_stored_zip(files: &[(&str, &[u8])]) -> Vec<u8>
    {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data) in files {
            let offset = out.len() as u32;
            let nb = name.as_bytes();
            let sz = data.len() as u32;
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(nb);
            out.extend_from_slice(data);

            cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(nb);
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn extracts_html_tables_and_pdf_tounicode_cjk_text()
    {
        let (md, lines) = extract_document_preview(
            "html",
            b"<h1>Title</h1><p>Hello <strong>bold</strong> &amp; world</p><table><tr><th>K</th><th>V</th></tr><tr><td>A</td><td>1</td></tr></table>",
        )
        .unwrap();
        assert!(md.contains("# Title"));
        assert!(md.contains("**bold**"));
        assert!(md.contains("| K | V |"));
        assert!(lines >= 4);

        let fake_pdf = b"%PDF-1.4\n1 0 obj\nstream\n1 beginbfchar\n<0001> <4E2D>\nendbfchar\nendstream\nendobj\n2 0 obj\nstream\nBT (Hello PDF) Tj <0001> Tj <FEFF6587> Tj ET\nendstream\nendobj\n";
        let (pdf_md, _) = extract_document_preview("pdf", fake_pdf).unwrap();
        assert!(pdf_md.contains("Hello PDF"));
        assert!(pdf_md.contains("中文"));
    }

    #[test]
    fn extracts_docx_headings_tables_and_xlsx_named_sparse_sheets()
    {
        let doc_xml = br#"<w:document><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Design Spec</w:t></w:r></w:p>
            <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Key</w:t></w:r><w:r><w:t> detail</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Col1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Col2</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p><w:r><w:t>Val1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Val2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        </w:body></w:document>"#;
        let docx = build_stored_zip(&[("word/document.xml", doc_xml)]);
        let (docx_md, _) = extract_document_preview("docx", &docx).unwrap();
        assert!(docx_md.contains("# Design Spec"));
        assert!(docx_md.contains("**Key**"));
        assert!(docx_md.contains("| Col1 | Col2 |"));

        let wb_xml = br#"<workbook><sheets><sheet name="Q4 Summary" r:id="rId1"/></sheets></workbook>"#;
        let rels_xml = br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#;
        let sh_xml =
            br#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="C1" t="inlineStr"><is><t>Total</t></is></c></row></sheetData></worksheet>"#;
        let xlsx = build_stored_zip(&[("xl/workbook.xml", wb_xml), ("xl/_rels/workbook.xml.rels", rels_xml), ("xl/worksheets/sheet1.xml", sh_xml)]);
        let (xlsx_md, _) = extract_document_preview("xlsx", &xlsx).unwrap();
        assert!(xlsx_md.contains("## Q4 Summary"));
        assert!(xlsx_md.contains("| Item |  | Total |"));
    }
}
