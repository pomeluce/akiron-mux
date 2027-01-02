//! Built-in pure-Rust PDF page viewer & non-blocking async rich document loader (`#39`, `#43`).

use std::path::Path;

use akmux_protocol::{ReadWorkspaceFileParams, RpcRequest, RpcResponse, WorkspaceFilePreview};
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

/// Returns `true` for rich document files decoded/rasterized off the UI thread (`#39`, `#43`).
pub(in crate::ui) fn is_rich_document_rel_path(rel_path: &str) -> bool
{
    let ext = Path::new(rel_path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "pdf" | "docx" | "doc" | "xlsx" | "xls" | "pptx" | "ppt" | "odt" | "ods" | "odp" | "rtf" | "html" | "htm" | "xhtml"
    )
}

impl AkironMuxApp
{
    /// Computes the live available width inside the Files Inspector preview pane (`#43`).
    pub(super) fn file_preview_fit_width(&self, min_w: f32, max_w: f32) -> f32
    {
        let tree_w = self.state.files_tree_width_px.clamp(150.0, 460.0);
        self.files_pane_bounds
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(|b| (f32::from(b.size.width) - tree_w - 64.0).clamp(min_w, max_w))
            .unwrap_or(680.0f32.clamp(min_w, max_w))
    }

    /// Opens a workspace file in the active CWD off the GPUI UI thread when it is a rich document.
    pub(in crate::ui) fn open_workspace_file_smart(&mut self, rel_path: String, cx: &mut Context<Self>)
    {
        let Some(cwd) = self.state.active_cwd() else {
            return;
        };
        self.open_workspace_file_in_cwd_smart(cwd, rel_path, cx);
    }

    /// Opens a workspace file in an explicit `cwd` asynchronously when it is a rich document.
    pub(in crate::ui) fn open_workspace_file_in_cwd_smart(&mut self, cwd: String, rel_path: String, cx: &mut Context<Self>)
    {
        if !is_rich_document_rel_path(&rel_path) {
            self.file_preview_load_seq = self.file_preview_load_seq.wrapping_add(1);
            self.file_preview_loading_path = None;
            let _ = self.state.open_workspace_file_in_cwd(&cwd, &rel_path);
            cx.notify();
            return;
        }
        let req = RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams {
            cwd,
            rel_path: rel_path.clone(),
            max_bytes: None,
        });
        self.spawn_async_document_preview(rel_path, req, cx);
    }

    /// Opens an external host file asynchronously when it is a rich document.
    pub(in crate::ui) fn open_external_host_file_smart(&mut self, path: String, cx: &mut Context<Self>)
    {
        if !is_rich_document_rel_path(&path) {
            self.file_preview_load_seq = self.file_preview_load_seq.wrapping_add(1);
            self.file_preview_loading_path = None;
            let _ = self.state.open_external_host_file(&path);
            cx.notify();
            return;
        }
        let req = RpcRequest::ReadHostFile {
            path: path.clone(),
            max_bytes: None,
        };
        self.spawn_async_document_preview(path, req, cx);
    }

    fn spawn_async_document_preview(&mut self, loading_key: String, req: RpcRequest, cx: &mut Context<Self>)
    {
        let Some(client) = self.state.active_client() else {
            return;
        };
        let host_id = self.state.active_host_id.clone();
        self.file_preview_load_seq = self.file_preview_load_seq.wrapping_add(1);
        let load_seq = self.file_preview_load_seq;
        self.file_preview_loading_path = Some(loading_key);
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = cx.background_executor().spawn(async move { client.call(req) }).await;
            let _ = weak.update(cx, |this, cx| {
                if this.state.active_host_id != host_id || this.file_preview_load_seq != load_seq {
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

    /// Renders a clean non-blocking loading view while a rich document parses/renders in-process.
    pub(super) fn render_file_preview_loading(&self, loading_rel: &str, p: NeutralPalette) -> AnyElement
    {
        let lang = self.state.language;
        let display_name = Path::new(loading_rel).file_name().and_then(|n| n.to_str()).unwrap_or(loading_rel);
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
                Language::ZhCn => format!("正在解析渲染 {display_name}…"),
                Language::English => format!("Rendering preview for {display_name}…"),
            }))
            .into_any_element()
    }

    /// Shared Office-style top document toolbar (badge + summary + zoom controls).
    pub(super) fn render_doc_zoom_toolbar(
        &self,
        badge_label: String,
        badge_rgb: u32,
        summary_text: String,
        zoom_range: (f32, f32),
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> Div
    {
        let (min_zoom, max_zoom) = zoom_range;
        let lang = self.state.language;
        let zoom = (self.file_image_zoom * 100.0).round().clamp(min_zoom * 100.0, max_zoom * 100.0) / 100.0;
        let is_fit = (zoom - 1.0).abs() < 0.01;
        div()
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
                            .bg(rgba((badge_rgb << 8) | if p.is_dark { 0x26 } else { 0x18 }))
                            .flex()
                            .items_center()
                            .text_size(px(10.5))
                            .line_height(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(badge_rgb))
                            .child(badge_label),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(summary_text)),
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
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_image_zoom = (this.file_image_zoom - 0.15).clamp(min_zoom, max_zoom);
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
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_image_zoom = (this.file_image_zoom + 0.15).clamp(min_zoom, max_zoom);
                                cx.notify();
                            }))
                            .child(lucide(IconName::ZoomIn, 12., p.text_primary)),
                    ),
            )
    }

    /// Renders built-in pure-Rust `hayro` PDF rasterized pages with responsive fit-to-pane width (`#43`).
    pub(super) fn render_visual_pages_view(&self, prev: &WorkspaceFilePreview, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let zoom = (self.file_image_zoom * 100.0).round().clamp(50.0, 250.0) / 100.0;
        let desk_bg = if p.is_dark { rgb(0x14151A) } else { rgb(0xE6E9EF) };
        let rendered_count = self.cached_file_doc_pages.len() as u32;
        let total_pages = prev.total_pages.unwrap_or(rendered_count).max(rendered_count);
        let badge = match lang {
            Language::ZhCn => "PDF 引擎".to_owned(),
            Language::English => "PDF Engine".to_owned(),
        };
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

        let toolbar = self.render_doc_zoom_toolbar(badge, 0xDC2626, page_summary, (0.5, 2.5), p, cx);
        let fit_w = self.file_preview_fit_width(320.0, 860.0);
        let base_page_w = (fit_w * zoom).clamp(240.0, 2100.0);

        let mut stack = div().min_w_full().py_5().px_5().pr_7().flex().flex_col().items_center().gap_5();
        for pg in &self.cached_file_doc_pages {
            let aspect = (pg.height_px.max(1) as f32) / (pg.width_px.max(1) as f32);
            let disp_w = base_page_w;
            let disp_h = (disp_w * aspect).clamp(160.0, 3200.0);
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
