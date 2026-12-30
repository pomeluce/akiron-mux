//! Pure-Rust document preview extraction for common non-plain-text formats (`#3`, `#13`):
//! - Office Open XML (`.docx`, `.xlsx`, `.pptx`) and OpenDocument (`.odt`) via zero-dep ZIP + `flate2` XML extraction
//! - PDF (`.pdf`) via lightweight text/object stream extraction (`FlateDecode` + `Tj`/`TJ` operators)
//! - HTML (`.html`, `.htm`, `.xhtml`) via tag-stripping structured text/Markdown preview

mod pdf_html;
mod zip_office;

const MAX_EXTRACTED_CHARS: usize = 200_000;

pub(crate) fn document_format_for_ext(ext: &str) -> Option<&'static str>
{
    match ext {
        "docx" => Some("docx"),
        "xlsx" => Some("xlsx"),
        "pptx" => Some("pptx"),
        "odt" => Some("odt"),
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
        "xlsx" => zip_office::extract_xlsx(bytes)?,
        "pptx" => zip_office::extract_pptx(bytes)?,
        "odt" => zip_office::extract_odt(bytes)?,
        "pdf" => pdf_html::extract_pdf(bytes),
        "html" => pdf_html::extract_html(bytes),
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

    #[test]
    fn extracts_html_and_pdf_literal_text()
    {
        let (md, lines) = extract_document_preview("html", b"<h1>Title</h1><p>Hello &amp; world</p>").unwrap();
        assert!(md.contains("# Title"));
        assert!(md.contains("Hello & world"));
        assert!(lines >= 2);

        let fake_pdf = b"%PDF-1.4\n1 0 obj\n<< /Length 28 >>\nstream\nBT (Hello PDF World) Tj ET\nendstream\nendobj\n";
        let (pdf_md, _) = extract_document_preview("pdf", fake_pdf).unwrap();
        assert!(pdf_md.contains("Hello PDF World"));
    }
}
