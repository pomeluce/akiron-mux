//! Built-in pure-Rust Word / WPS Writer A4 Paper Document Viewer (`#43`).
//!
//! Renders `WorkspaceWordDoc` (`.docx`, `.odt`, `.rtf`) on authentic white paper sheets with
//! real page breaks, headers & footers, inline `StyledText` formatting (bold, italic, underline,
//! strikethrough, colors, highlights, links), alignment, callout borders, embedded images,
//! and multi-column shaded tables.

use akmux_protocol::{WorkspaceFilePreview, WorkspaceTextAlign, WorkspaceWordBlock, WorkspaceWordDoc};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::office_primitives::{build_styled_runs_text, render_office_table, rgb_luminance};
use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Renders `WorkspaceWordDoc` (`.docx`, `.odt`, `.rtf`) as authentic white A4/Landscape paper sheets (`#43`).
    pub(super) fn render_word_document_view(&self, prev: &WorkspaceFilePreview, doc: &WorkspaceWordDoc, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let zoom = (self.file_image_zoom * 100.0).round().clamp(60.0, 180.0) / 100.0;
        let desk_bg = if p.is_dark { rgb(0x14151A) } else { rgb(0xE6E9EF) };
        let fmt_badge = prev.document_format.as_deref().unwrap_or("DOCX").to_ascii_uppercase();
        let page_count = doc.pages.len().max(1);
        let summary = match lang {
            Language::ZhCn => format!("共 {page_count} 页 · 内置文档引擎"),
            Language::English => format!("{page_count} page(s) · Built-in Doc Engine"),
        };

        let toolbar = self.render_doc_zoom_toolbar(fmt_badge, 0x2563EB, summary, (0.6, 1.8), p, cx);
        let max_paper = if doc.landscape { 960.0 } else { 794.0 };
        let fit_w = self.file_preview_fit_width(340.0, max_paper);
        let paper_w = (fit_w * zoom).clamp(280.0, 1480.0);
        let scale = (paper_w / 760.0).clamp(0.72, 1.55);
        let pad_x = (54.0 * scale).clamp(22.0, 84.0);
        let pad_y = (44.0 * scale).clamp(20.0, 68.0);
        let min_page_h = if doc.landscape { paper_w * 0.70 } else { paper_w * 1.18 };

        let mut stack = div().min_w_full().py_5().px_5().pr_7().flex().flex_col().items_center().gap_5();
        for pg in &doc.pages {
            let mut body = div().flex_1().flex().flex_col().gap(px(5. * scale));
            for block in &pg.blocks {
                body = body.child(self.render_word_block(block, paper_w - pad_x * 2.0, scale));
            }

            let page_sheet = div()
                .w(px(paper_w))
                .min_h(px(min_page_h))
                .rounded(px(4.))
                .bg(rgb(0xFFFFFF))
                .border_1()
                .border_color(if p.is_dark { rgb(0x2F323C) } else { rgb(0xCBD5E1) })
                .shadow_md()
                .px(px(pad_x))
                .py(px(pad_y))
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(16. * scale))
                .when_some(doc.header_text.as_ref(), |el, hdr| {
                    el.child(
                        div()
                            .pb(px(6. * scale))
                            .border_b_1()
                            .border_color(rgb(0xE2E8F0))
                            .text_size(px((10.5 * scale).clamp(9.0, 14.0)))
                            .text_color(rgb(0x64748B))
                            .child(hdr.clone()),
                    )
                })
                .child(body)
                .child(
                    div()
                        .pt(px(8. * scale))
                        .border_t_1()
                        .border_color(rgb(0xF1F5F9))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px((10.5 * scale).clamp(9.0, 14.0)))
                        .text_color(rgb(0x94A3B8))
                        .child(doc.footer_text.clone().unwrap_or_default())
                        .child(format!("{} / {page_count}", pg.page_number)),
                );

            stack = stack.child(page_sheet);
        }

        div()
            .w_full()
            .min_h_full()
            .bg(desk_bg)
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().id("word-doc-hscroll").w_full().overflow_x_scroll().child(stack))
            .into_any_element()
    }

    fn render_word_block(&self, block: &WorkspaceWordBlock, inner_w: f32, scale: f32) -> AnyElement
    {
        match block {
            WorkspaceWordBlock::HorizontalRule => div().w_full().my(px(8. * scale)).h(px(1.)).bg(rgb(0xCBD5E1)).into_any_element(),
            WorkspaceWordBlock::Image {
                media_id,
                width_px,
                height_px,
                align,
            } => {
                if let Some(arc_img) = self.cached_doc_media.get(media_id).cloned() {
                    let raw_w = f32::from((*width_px).max(60)) * scale;
                    let raw_h = f32::from((*height_px).max(40)) * scale;
                    let max_w = inner_w.max(120.0);
                    let ratio = if raw_w > max_w { max_w / raw_w } else { 1.0 };
                    let w = (raw_w * ratio).clamp(48.0, max_w);
                    let h = (raw_h * ratio).clamp(32.0, 900.0);
                    div()
                        .w_full()
                        .my(px(6. * scale))
                        .flex()
                        .when(*align == WorkspaceTextAlign::Center, |el| el.justify_center())
                        .when(*align == WorkspaceTextAlign::Right, |el| el.justify_end())
                        .child(img(arc_img).w(px(w)).h(px(h)).object_fit(ObjectFit::Contain))
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            WorkspaceWordBlock::Table { rows, col_weights } => div()
                .w_full()
                .my(px(6. * scale))
                .child(render_office_table(rows, col_weights, scale, false))
                .into_any_element(),
            WorkspaceWordBlock::Paragraph {
                align,
                heading_level,
                indent_px,
                list_marker,
                bg_rgb,
                border_left_rgb,
                space_before_px,
                space_after_px,
                runs,
            } => {
                let max_run_pt = runs.iter().map(|r| r.font_size_x10).max().unwrap_or(0);
                let base_px = match heading_level {
                    Some(1) => 22.0,
                    Some(2) => 17.5,
                    Some(3) => 14.5,
                    Some(4) => 13.5,
                    _ if max_run_pt > 0 => (f32::from(max_run_pt) / 10.0 * 1.25).clamp(10.5, 34.0),
                    _ => 13.5,
                } * scale;
                let default_ink = match (bg_rgb, heading_level) {
                    (Some(bg), _) if rgb_luminance(*bg) < 0.45 => 0xFFFFFF,
                    (_, Some(1)) => 0x1E3A5F,
                    (_, Some(2)) => 0x1F2937,
                    _ => 0x1F2328,
                };
                let styled = build_styled_runs_text(runs, default_ink);
                let mt_px = if *space_before_px > 0 {
                    f32::from(*space_before_px) * scale
                } else {
                    match heading_level {
                        Some(1) => 12.0 * scale,
                        Some(2) => 10.0 * scale,
                        Some(_) => 7.0 * scale,
                        None => 0.0,
                    }
                };
                let mb_px = if *space_after_px > 0 {
                    f32::from(*space_after_px) * scale
                } else if heading_level.is_some() {
                    5.0 * scale
                } else {
                    3.0 * scale
                };

                let text_el = div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(base_px))
                    .line_height(px(base_px * 1.58))
                    .text_color(rgb(default_ink))
                    .when(heading_level.is_some(), |el| el.font_weight(FontWeight::BOLD))
                    .when(*align == WorkspaceTextAlign::Center, |el| el.text_center())
                    .when(*align == WorkspaceTextAlign::Right, |el| el.text_right())
                    .child(styled);

                div()
                    .w_full()
                    .mt(px(mt_px))
                    .mb(px(mb_px))
                    .pl(px(f32::from(*indent_px) * scale))
                    .when_some(*bg_rgb, |el, bg| el.px(px(10. * scale)).py(px(6. * scale)).rounded(px(4.)).bg(rgb(bg)))
                    .when_some(*border_left_rgb, |el, bc| el.pl(px(12. * scale)).border_l_4().border_color(rgb(bc)))
                    .when(*heading_level == Some(1), |el| el.pb(px(4. * scale)).border_b_1().border_color(rgb(0xE2E8F0)))
                    .flex()
                    .items_start()
                    .gap(px(6. * scale))
                    .when_some(list_marker.as_ref(), |el, marker| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .min_w(px(14. * scale))
                                .text_size(px(base_px))
                                .line_height(px(base_px * 1.58))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0x475569))
                                .child(marker.clone()),
                        )
                    })
                    .child(text_el)
                    .into_any_element()
            }
        }
    }
}
