//! High-fidelity WPS / MS Office / PDF Viewer multi-page renderer & async document loader (`#39`).

use akmux_protocol::{ReadWorkspaceFileParams, RpcRequest, RpcResponse, WorkspaceFilePreview};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

/// Returns `true` for rich document files that may invoke native PDF/Office rendering on the daemon.
pub(super) fn is_rich_document_rel_path(rel_path: &str) -> bool
{
    let ext = std::path::Path::new(rel_path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "pdf" | "docx" | "doc" | "xlsx" | "xls" | "pptx" | "ppt" | "odt" | "ods" | "odp" | "rtf" | "html" | "htm" | "xhtml"
    )
}

impl AkironMuxApp
{
    /// Opens a workspace file off the GPUI UI thread when it is a rich document (PDF/Office/HTML)
    /// so LibreOffice / WPS / WinRT / Poppler rendering never freezes the window (`#39`).
    pub(super) fn open_workspace_file_smart(&mut self, rel_path: String, cx: &mut Context<Self>)
    {
        if !is_rich_document_rel_path(&rel_path) {
            self.file_preview_loading_path = None;
            let _ = self.state.open_workspace_file(&rel_path);
            cx.notify();
            return;
        }
        let Some(cwd) = self.state.active_cwd() else {
            return;
        };
        let Some(client) = self.state.active_client() else {
            return;
        };
        let host_id = self.state.active_host_id.clone();
        self.file_preview_loading_path = Some(rel_path.clone());
        cx.notify();

        let rel_req = rel_path.clone();
        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    client.call(RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams {
                        cwd,
                        rel_path: rel_req,
                        max_bytes: None,
                    }))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.state.active_host_id != host_id || this.file_preview_loading_path.as_deref() != Some(rel_path.as_str()) {
                    return;
                }
                this.file_preview_loading_path = None;
                if let Ok(RpcResponse::WorkspaceFilePreview(preview)) = this.state.record_error(res) {
                    this.state.workspace_file_preview = Some(*preview);
                    this.state.files_markdown_source_mode = false;
                    this.state.sync_watched_workspace();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Renders a clean non-blocking loading view while a rich document renders on the daemon (`#39`).
    pub(super) fn render_file_preview_loading(&self, loading_rel: &str, p: NeutralPalette) -> AnyElement
    {
        let lang = self.state.language;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(p.canvas_bg))
            .p_6()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(lucide(IconName::LoaderCircle, 22., p.accent_bg))
            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(match lang {
                Language::ZhCn => format!("正在高保真渲染 {loading_rel}…"),
                Language::English => format!("Rendering preview for {loading_rel}…"),
            }))
            .into_any_element()
    }

    /// Renders crisp rasterized visual pages (`Poppler` / `WinRT PDF` / `LibreOffice` / `WPS Office` /
    /// `MS Office` / `Chromium`) with realistic desk canvas, zoom toolbar, and page counters (`#39`).
    pub(super) fn render_visual_pages_view(&self, prev: &WorkspaceFilePreview, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let zoom = (self.file_image_zoom * 100.0).round().clamp(50.0, 250.0) / 100.0;
        let is_fit = (zoom - 1.0).abs() < 0.01;
        let desk_bg = if p.is_dark { rgb(0x14151A) } else { rgb(0xE6E9EF) };
        let rendered_count = self.cached_file_doc_pages.len() as u32;
        let total_pages = prev.total_pages.unwrap_or(rendered_count).max(rendered_count);
        let engine = prev.renderer_engine.as_deref().unwrap_or("Native");

        let page_summary = if rendered_count < total_pages {
            match lang {
                Language::ZhCn => format!("前 {rendered_count} / 共 {total_pages} 页"),
                Language::English => format!("First {rendered_count} of {total_pages} pages"),
            }
        } else {
            match lang {
                Language::ZhCn => format!("共 {total_pages} 页"),
                Language::English => format!("{total_pages} pages"),
            }
        };

        let toolbar = div()
            .w_full()
            .px_4()
            .py_2()
            .bg(rgb(p.sidebar_bg))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .h(px(20.))
                            .px_2()
                            .rounded_full()
                            .bg(rgba((p.accent_bg << 8) | if p.is_dark { 0x24 } else { 0x16 }))
                            .flex()
                            .items_center()
                            .text_size(px(10.5))
                            .line_height(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.accent_bg))
                            .child(engine.to_owned()),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(page_summary)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("doc-page-zoom-out")
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_image_zoom = (this.file_image_zoom - 0.2).clamp(0.5, 2.5);
                                cx.notify();
                            }))
                            .child(lucide(IconName::ZoomOut, 12., p.text_primary)),
                    )
                    .child(
                        div()
                            .id("doc-page-zoom-reset")
                            .h(px(24.))
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_image_zoom = 1.0;
                                cx.notify();
                            }))
                            .child(if is_fit {
                                match lang {
                                    Language::ZhCn => "适应宽".into(),
                                    Language::English => "Fit".into(),
                                }
                            } else {
                                format!("{}%", (zoom * 100.0).round() as u32)
                            }),
                    )
                    .child(
                        div()
                            .id("doc-page-zoom-in")
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_image_zoom = (this.file_image_zoom + 0.2).clamp(0.5, 2.5);
                                cx.notify();
                            }))
                            .child(lucide(IconName::ZoomIn, 12., p.text_primary)),
                    ),
            );

        let base_page_w = 720.0f32 * zoom;
        let mut stack = div().min_w_full().py_5().px_5().pr_7().flex().flex_col().items_center().gap_5();
        for pg in &self.cached_file_doc_pages {
            let aspect = (pg.height_px.max(1) as f32) / (pg.width_px.max(1) as f32);
            let disp_w = base_page_w;
            let disp_h = (disp_w * aspect).clamp(180.0, 2800.0);
            stack = stack.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .rounded_md()
                            .bg(rgb(0xFFFFFF))
                            .border_1()
                            .border_color(if p.is_dark { rgb(0x2F323C) } else { rgb(0xCBD5E1) })
                            .shadow_md()
                            .overflow_hidden()
                            .when(is_fit, |el| el.max_w_full())
                            .child(img(pg.image.clone()).w(px(disp_w)).h(px(disp_h)).object_fit(ObjectFit::Contain)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_secondary))
                            .child(format!("{} / {total_pages}", pg.page_number)),
                    ),
            );
        }

        div()
            .w_full()
            .min_h_full()
            .bg(desk_bg)
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().id("doc-pages-hscroll").w_full().overflow_x_scroll().child(stack))
            .into_any_element()
    }
}
