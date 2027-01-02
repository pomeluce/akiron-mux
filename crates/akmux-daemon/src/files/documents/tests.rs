use super::*;

/// Builds a minimal valid Stored-mode ZIP archive in memory for unit-testing DOCX/XLSX/PPTX extractors.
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
    let html = parse_document(
        "html",
        b"<h1>Title</h1><p>Hello <strong>bold</strong> &amp; world</p><table><tr><th>K</th><th>V</th></tr><tr><td>A</td><td>1</td></tr></table>",
    )
    .unwrap();
    assert!(html.markdown.contains("# Title"));
    assert!(html.markdown.contains("**bold**"));
    assert!(html.markdown.contains("| K | V |"));
    assert!(html.line_count >= 4);

    let fake_pdf = b"%PDF-1.4\n1 0 obj\nstream\n1 beginbfchar\n<0001> <4E2D>\nendbfchar\nendstream\nendobj\n2 0 obj\nstream\nBT (Hello PDF) Tj <0001> Tj <FEFF6587> Tj ET\nendstream\nendobj\n";
    let pdf = parse_document("pdf", fake_pdf).unwrap();
    assert!(pdf.markdown.contains("Hello PDF"));
    assert!(pdf.markdown.contains("中文"));
}

#[test]
fn single_pass_parses_docx_xlsx_rtf_pptx_structured_and_markdown()
{
    let doc_xml = br#"<w:document><w:body>
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Design Spec</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:bCs/><w:b/></w:rPr><w:t>Key</w:t></w:r><w:r><w:t> detail</w:t></w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Col1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Col2</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>Val1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Val2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
    </w:body></w:document>"#;
    let docx = build_stored_zip(&[("word/document.xml", doc_xml)]);
    let parsed_docx = parse_document("docx", &docx).unwrap();
    assert!(parsed_docx.markdown.contains("# Design Spec"));
    assert!(parsed_docx.markdown.contains("**Key**"));
    assert!(parsed_docx.markdown.contains("| Col1 | Col2 |"));
    let Some(WorkspaceStructuredDoc::Word(wdoc)) = parsed_docx.structured_doc else {
        panic!("expected structured Word doc");
    };
    assert_eq!(wdoc.pages.len(), 1);
    assert!(wdoc.pages[0].blocks.len() >= 3);

    let wb_xml = br#"<workbook><sheets><sheet name="Q4 Summary" r:id="rId1"/></sheets></workbook>"#;
    let rels_xml = br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#;
    let styles_xml = br#"<styleSheet><fonts><font/><font><b val="0"/><i val="false"/></font><font><b/></font></fonts><fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FF112233"/></patternFill></fill></fills><cellXfs><xf fontId="1" fillId="1"/></cellXfs></styleSheet>"#;
    let sh_xml =
        br#"<worksheet><sheetData><row r="1"><c r="A1" s="0" t="inlineStr"><is><t>Item</t></is></c><c r="C1" t="inlineStr"><is><t>Total</t></is></c></row></sheetData></worksheet>"#;
    let xlsx = build_stored_zip(&[
        ("xl/workbook.xml", wb_xml),
        ("xl/_rels/workbook.xml.rels", rels_xml),
        ("xl/styles.xml", styles_xml),
        ("xl/worksheets/sheet1.xml", sh_xml),
    ]);
    let parsed_xlsx = parse_document("xlsx", &xlsx).unwrap();
    assert!(parsed_xlsx.markdown.contains("## Q4 Summary"));
    assert!(parsed_xlsx.markdown.contains("| Item |  | Total |"));
    let Some(WorkspaceStructuredDoc::Spreadsheet(sdoc)) = parsed_xlsx.structured_doc else {
        panic!("expected structured Spreadsheet doc");
    };
    assert_eq!(sdoc.sheets[0].rows[0].cells[0].bg_rgb, Some(0x112233));
    assert!(!sdoc.sheets[0].rows[0].cells[0].bold);

    let rtf = br#"{\rtf1\ansi{\colortbl;\red31\green78\blue121;}\qc\b\cf1\fs28 Title\par\ql\plain Hello \i world\i0\page Page Two}"#;
    let parsed_rtf = parse_document("rtf", rtf).unwrap();
    let Some(WorkspaceStructuredDoc::Word(rdoc)) = parsed_rtf.structured_doc else {
        panic!("expected structured RTF doc");
    };
    assert_eq!(rdoc.pages.len(), 2);

    let pres_xml = br#"<p:presentation><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#;
    let slide1_xml = br#"<p:sld><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="0F172A"/></a:solidFill></p:bgPr></p:bg><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="609600" y="685800"/><a:ext cx="10972800" cy="1371600"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:rPr kumimoji="1" sz="3200" b="1"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:rPr><a:t>Q4 Deck</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;
    let pptx = build_stored_zip(&[("ppt/presentation.xml", pres_xml), ("ppt/slides/slide1.xml", slide1_xml)]);
    let parsed_pptx = parse_document("pptx", &pptx).unwrap();
    assert!(parsed_pptx.markdown.contains("Q4 Deck"));
    let Some(WorkspaceStructuredDoc::Presentation(pdoc)) = parsed_pptx.structured_doc else {
        panic!("expected structured PPTX deck");
    };
    let WorkspaceSlideElement::TextBox { paragraphs, .. } = &pdoc.slides[0].elements[0] else {
        panic!("expected textbox");
    };
    assert!(!paragraphs[0].runs[0].italic, "kumimoji=\"1\" must not trigger italic");
}

#[test]
fn guards_utf8_boundaries_and_overflow_in_parsers()
{
    // D1: non-ASCII in parse_hex_rgb and malformed RTF \' followed by UTF-8 bytes must not panic.
    assert_eq!(zip_office::parse_hex_rgb("中中12"), None);
    let weird_rtf = "{\\rtf1\\ansi \\'中文 ok}".as_bytes();
    let rtf = parse_document("rtf", weird_rtf).unwrap();
    assert!(rtf.markdown.contains("ok"));

    // L1: xml_attr boundary & huge Excel column ref overflow safety.
    assert_eq!(zip_office::xml_attr(r#"<a:rPr kumimoji="1" b="1">"#, "i"), None);
    assert_eq!(zip_office::xml_attr(r#"<a:off cx="999" x="42"/>"#, "x"), Some("42"));
    assert_eq!(xlsx_rich::col_index_from_ref("AAAAAAAAAAAAAAAAAAAA1"), None);
}
