use akmux_protocol::*;

#[test]
fn workspace_file_preview_and_structured_doc_roundtrip_json()
{
    let preview = WorkspaceFilePreview {
        rel_path: "docs/report.docx".into(),
        kind: WorkspaceFileContentKind::Document,
        size_bytes: 2048,
        line_count: 12,
        language: Some("markdown".into()),
        text: Some("# Report".into()),
        base64_data: None,
        mime_type: Some("application/docx".into()),
        git_status: WorkspaceFileGitStatus::Modified,
        is_external: false,
        full_path: Some("/work/docs/report.docx".into()),
        document_format: Some("docx".into()),
        rendered_pages: vec![WorkspaceDocumentPage {
            page_number: 1,
            width_px: 1240,
            height_px: 1754,
            mime_type: "image/png".into(),
            base64_data: "iVBORw==".into(),
        }],
        total_pages: Some(1),
        renderer_engine: Some("Built-in".into()),
        structured_doc: Some(WorkspaceStructuredDoc::Word(WorkspaceWordDoc {
            landscape: false,
            header_text: Some("Header".into()),
            footer_text: None,
            pages: vec![WorkspaceWordPage {
                page_number: 1,
                blocks: vec![WorkspaceWordBlock::HorizontalRule],
            }],
            media: vec![],
        })),
    };
    let encoded = serde_json::to_string(&preview).unwrap();
    let decoded: WorkspaceFilePreview = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, preview);
}
