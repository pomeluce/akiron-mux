//! Built-in pure-Rust PowerPoint / WPS Presentation Positioned Slide Canvas Viewer (`#43`).
//!
//! Renders `WorkspacePresentationDoc` (`.pptx`) at true 16:9 / 4:3 aspect ratio with parsed slide
//! backgrounds, theme colors, absolutely-positioned text boxes/cards/images/tables, and Speaker Notes.

use akmux_protocol::{WorkspaceFilePreview, WorkspacePresentationDoc, WorkspaceSlide, WorkspaceSlideElement, WorkspaceTextAlign};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::office_primitives::{build_styled_runs_text, render_office_table, rgb_luminance};
use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Renders `WorkspacePresentationDoc` as authentic positioned slide canvases with speaker notes (`#43`).
    pub(super) fn render_presentation_view(&self, prev: &WorkspaceFilePreview, deck: &WorkspacePresentationDoc, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let zoom = (self.file_image_zoom * 100.0).round().clamp(60.0, 180.0) / 100.0;
        let desk_bg = if p.is_dark { rgb(0x14151A) } else { rgb(0xE6E9EF) };
        let fmt_badge = prev.document_format.as_deref().unwrap_or("PPTX").to_ascii_uppercase();
        let total = deck.slides.len().max(1);
        let summary = match lang {
            Language::ZhCn => format!("共 {total} 页幻灯片 · 内置演示引擎"),
            Language::English => format!("{total} slide(s) · Built-in Deck Engine"),
        };
        let toolbar = self.render_doc_zoom_toolbar(fmt_badge, 0xD24726, summary, (0.6, 1.8), p, cx);

        let aspect = (deck.height_units.max(1) as f32) / (deck.width_units.max(1) as f32);
        let fit_w = self.file_preview_fit_width(360.0, 860.0);
        let slide_w = (fit_w * zoom).clamp(300.0, 1540.0);
        let slide_h = (slide_w * aspect).clamp(180.0, 1100.0);
        let scale = (slide_w / 960.0).clamp(0.45, 1.65);

        let mut stack = div().min_w_full().py_5().px_5().pr_7().flex().flex_col().items_center().gap_6();
        for slide in &deck.slides {
            stack = stack.child(self.render_single_slide(slide, total, slide_w, slide_h, scale, p));
        }

        div()
            .w_full()
            .min_h_full()
            .bg(desk_bg)
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().id("ppt-slides-hscroll").w_full().overflow_x_scroll().child(stack))
            .into_any_element()
    }

    fn render_single_slide(&self, slide: &WorkspaceSlide, total: usize, slide_w: f32, slide_h: f32, scale: f32, p: NeutralPalette) -> Div
    {
        let bg_hex = slide.bg_rgb.unwrap_or(0xFFFFFF);
        let slide_default_ink = if rgb_luminance(bg_hex) < 0.45 { 0xF8FAFC } else { 0x1F2328 };

        let mut canvas = div()
            .relative()
            .w(px(slide_w))
            .h(px(slide_h))
            .rounded(px(6.))
            .bg(rgb(bg_hex))
            .border_1()
            .border_color(if p.is_dark { rgb(0x343844) } else { rgb(0xCBD5E1) })
            .shadow_md()
            .overflow_hidden();

        for elem in &slide.elements {
            match elem {
                WorkspaceSlideElement::TextBox {
                    x_bp,
                    y_bp,
                    w_bp,
                    h_bp,
                    bg_rgb,
                    border_rgb,
                    is_title,
                    paragraphs,
                } => {
                    let left = slide_w * (f32::from(*x_bp) / 10_000.0);
                    let top = slide_h * (f32::from(*y_bp) / 10_000.0);
                    let w = (slide_w * (f32::from(*w_bp) / 10_000.0)).max(24.0);
                    let h = (slide_h * (f32::from(*h_bp) / 10_000.0)).max(18.0);
                    let box_ink = bg_rgb.map(|bg| if rgb_luminance(bg) < 0.45 { 0xFFFFFF } else { 0x1F2328 }).unwrap_or(slide_default_ink);

                    let mut box_div = div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(w))
                        .min_h(px(h))
                        .px(px(6. * scale))
                        .py(px(4. * scale))
                        .overflow_hidden()
                        .when_some(*bg_rgb, |el, bg| el.rounded(px(4. * scale)).bg(rgb(bg)))
                        .when_some(*border_rgb, |el, bc| el.border_1().border_color(rgb(bc)))
                        .flex()
                        .flex_col()
                        .gap(px(4. * scale));

                    for para in paragraphs {
                        let max_pt = para.runs.iter().map(|r| r.font_size_x10).max().unwrap_or(if *is_title { 280 } else { 150 });
                        let font_px = ((f32::from(max_pt) / 10.0) * 1.25 * scale).clamp(9.5, 44.0);
                        let indent = f32::from(para.level) * 14.0 * scale;
                        let styled = build_styled_runs_text(&para.runs, box_ink);
                        box_div = box_div.child(
                            div()
                                .w_full()
                                .pl(px(indent))
                                .flex()
                                .items_start()
                                .gap(px(5. * scale))
                                .when(para.bullet, |el| {
                                    el.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(font_px))
                                            .line_height(px(font_px * 1.38))
                                            .text_color(rgb(box_ink))
                                            .child("•"),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(font_px))
                                        .line_height(px(font_px * 1.38))
                                        .text_color(rgb(box_ink))
                                        .when(*is_title, |el| el.font_weight(FontWeight::BOLD))
                                        .when(para.align == WorkspaceTextAlign::Center, |el| el.text_center())
                                        .when(para.align == WorkspaceTextAlign::Right, |el| el.text_right())
                                        .child(styled),
                                ),
                        );
                    }
                    canvas = canvas.child(box_div);
                }
                WorkspaceSlideElement::Image { x_bp, y_bp, w_bp, h_bp, media_id } => {
                    if let Some(arc_img) = self.cached_doc_media.get(media_id).cloned() {
                        let left = slide_w * (f32::from(*x_bp) / 10_000.0);
                        let top = slide_h * (f32::from(*y_bp) / 10_000.0);
                        let w = (slide_w * (f32::from(*w_bp) / 10_000.0)).max(24.0);
                        let h = (slide_h * (f32::from(*h_bp) / 10_000.0)).max(24.0);
                        canvas = canvas.child(
                            div()
                                .absolute()
                                .left(px(left))
                                .top(px(top))
                                .w(px(w))
                                .h(px(h))
                                .overflow_hidden()
                                .child(img(arc_img).w(px(w)).h(px(h)).object_fit(ObjectFit::Contain)),
                        );
                    }
                }
                WorkspaceSlideElement::Table { x_bp, y_bp, w_bp, h_bp, rows } => {
                    let left = slide_w * (f32::from(*x_bp) / 10_000.0);
                    let top = slide_h * (f32::from(*y_bp) / 10_000.0);
                    let w = (slide_w * (f32::from(*w_bp) / 10_000.0)).max(80.0);
                    let h = (slide_h * (f32::from(*h_bp) / 10_000.0)).max(40.0);
                    canvas = canvas.child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px(w))
                            .min_h(px(h))
                            .overflow_hidden()
                            .child(render_office_table(rows, &[], scale, true)),
                    );
                }
            }
        }

        // Slide number corner pill
        canvas = canvas.child(
            div()
                .absolute()
                .right(px(10.))
                .bottom(px(8.))
                .px_1p5()
                .py_0p5()
                .rounded_full()
                .bg(rgba(0x00000066))
                .text_size(px(10.))
                .text_color(rgb(0xFFFFFF))
                .child(format!("{} / {total}", slide.slide_number)),
        );

        let notes_label = match self.state.language {
            Language::ZhCn => "演讲者备注",
            Language::English => "Speaker Notes",
        };
        div().w(px(slide_w)).flex().flex_col().gap_1p5().child(canvas).when_some(slide.notes.as_ref(), |el, notes| {
            el.child(
                div()
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_secondary))
                            .child(lucide(IconName::StickyNote, 11., p.text_secondary))
                            .child(notes_label),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_primary)).child(notes.clone())),
            )
        })
    }
}
