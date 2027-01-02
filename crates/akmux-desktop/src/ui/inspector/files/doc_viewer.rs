//! Rich Files Inspector viewers: editorial Document Paper Sheet, multi-sheet XLSX tab shell,
//! stacked PPTX Slide Cards, and zoomable Image Canvas (`#28`).

use akmux_protocol::{WorkspaceFileContentKind, WorkspaceFilePreview, WorkspaceStructuredDoc};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::local_preview_server::register_local_preview_file;
use super::table_viewer::{parse_delimited_table, parse_markdown_sheets, render_styled_data_table};
use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

pub(super) fn file_header_icon(kind: WorkspaceFileContentKind, doc_fmt: Option<&str>, is_tabular: bool) -> IconName
{
    if kind == WorkspaceFileContentKind::Image {
        return IconName::Image;
    }
    if is_tabular || matches!(doc_fmt, Some("xlsx" | "xls" | "ods")) {
        return IconName::FileSpreadsheet;
    }
    match doc_fmt {
        Some("pptx" | "ppt" | "odp") => IconName::Presentation,
        Some("html") => IconName::Globe,
        _ => IconName::FileText,
    }
}

fn parse_pptx_slides(md: &str) -> Vec<(String, String)>
{
    let mut slides = Vec::new();
    let mut cur_title: Option<String> = None;
    let mut cur_body = String::new();
    for line in md.lines() {
        if let Some(h) = line.trim().strip_prefix("## ") {
            if let Some(t) = cur_title.take() {
                slides.push((t, cur_body.trim().to_owned()));
                cur_body.clear();
            }
            cur_title = Some(h.trim().to_owned());
        } else {
            cur_body.push_str(line);
            cur_body.push('\n');
        }
    }
    if let Some(t) = cur_title {
        slides.push((t, cur_body.trim().to_owned()));
    }
    slides
}

impl AkironMuxApp
{
    pub(super) fn render_document_preview_view(
        &self,
        prev: &WorkspaceFilePreview,
        browser_preview_path: Option<String>,
        size_label: String,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        // Tier 1: Built-in pure-Rust PDF rasterized pages (`hayro`, `#43`)
        if !self.cached_file_doc_pages.is_empty() && !self.state.files_markdown_source_mode {
            return self.render_visual_pages_view(prev, p, cx);
        }

        // Tier 2: Built-in pure-Rust rich Office document viewers (Word A4 paper, Excel styled grid, PPTX 16:9 canvas, `#43`)
        if !self.state.files_markdown_source_mode {
            match prev.structured_doc.as_ref() {
                Some(WorkspaceStructuredDoc::Word(w)) => return self.render_word_document_view(prev, w, p, cx),
                Some(WorkspaceStructuredDoc::Spreadsheet(wb)) => return self.render_spreadsheet_view(prev, wb, p, cx),
                Some(WorkspaceStructuredDoc::Presentation(deck)) => return self.render_presentation_view(prev, deck, p, cx),
                None => {}
            }
        }

        let lang = self.state.language;
        let content = prev.text.as_deref().unwrap_or("");
        let fmt = prev.document_format.as_deref().unwrap_or("doc").to_ascii_lowercase();
        let desk_bg = if p.is_dark { rgb(0x14151A) } else { rgb(0xE6E9EF) };
        let display_name = std::path::Path::new(&prev.rel_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&prev.rel_path)
            .to_owned();

        if fmt == "xlsx" && !self.state.files_markdown_source_mode {
            let sheets = parse_markdown_sheets(content);
            if !sheets.is_empty() {
                let active_idx = self.file_xlsx_sheet_idx.min(sheets.len().saturating_sub(1));
                let mut tab_bar = div().w_full().pb_2p5().flex().items_center().flex_wrap().gap_1p5();
                for (si, (name, rows)) in sheets.iter().enumerate() {
                    let active = si == active_idx;
                    let row_cnt = rows.len().saturating_sub(1);
                    tab_bar = tab_bar.child(
                        div()
                            .id(SharedString::from(format!("xlsx-sheet-tab-{si}")))
                            .h(px(28.))
                            .px_2p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if active { rgb(p.active_bg) } else { rgb(p.card_bg) })
                            .border_1()
                            .border_color(if active { rgb(p.accent_bg) } else { rgb(p.border) })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_xlsx_sheet_idx = si;
                                cx.notify();
                            }))
                            .child(lucide(IconName::FileSpreadsheet, 12., if active { p.accent_bg } else { p.text_secondary }))
                            .child(name.clone())
                            .child(div().text_size(px(10.5)).text_color(rgb(p.text_secondary)).child(format!("({row_cnt})"))),
                    );
                }
                let (_, active_rows) = &sheets[active_idx];
                return div()
                    .w_full()
                    .min_h_full()
                    .bg(desk_bg)
                    .p_4()
                    .pr_6()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(tab_bar)
                    .child(render_styled_data_table(active_rows, p, lang))
                    .into_any_element();
            }
        }

        if fmt == "pptx" && !self.state.files_markdown_source_mode {
            let slides = parse_pptx_slides(content);
            if !slides.is_empty() {
                let total = slides.len();
                let mut deck = div().w_full().max_w(px(760.)).mx_auto().p_5().pr_6().flex().flex_col().gap_5();
                for (si, (title, body)) in slides.into_iter().enumerate() {
                    let card = div()
                        .w_full()
                        .min_h(px(340.))
                        .rounded_lg()
                        .bg(rgb(p.card_bg))
                        .border_1()
                        .border_color(if p.is_dark { rgb(0x343844) } else { rgb(0xCBD5E1) })
                        .shadow_md()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_5()
                                .py_2p5()
                                .bg(rgb(p.sidebar_bg))
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(p.text_primary))
                                        .child(lucide(IconName::Presentation, 13., p.accent_bg))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(rgb(p.card_bg))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.text_secondary))
                                        .child(format!("{} / {total}", si + 1)),
                                ),
                        )
                        .child(div().flex_1().px_8().py_7().text_color(rgb(p.text_primary)).child(self.render_rich_markdown(
                            SharedString::from(format!("pptx-slide-{}-{si}", prev.rel_path)),
                            body,
                            false,
                            p,
                            cx,
                        )));
                    deck = deck.child(card);
                }
                return div().w_full().min_h_full().bg(desk_bg).child(deck).into_any_element();
            }
        }

        let fmt_badge = fmt.to_ascii_uppercase();
        let sheet = div()
            .w_full()
            .max_w(px(794.))
            .min_h(px(620.))
            .mx_auto()
            .rounded_md()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(if p.is_dark { rgb(0x343844) } else { rgb(0xCBD5E1) })
            .shadow_md()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_6()
                    .py_3()
                    .bg(rgb(p.sidebar_bg))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(lucide(if fmt == "html" { IconName::Globe } else { IconName::FileText }, 14., p.accent_bg))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text_primary))
                                    .truncate()
                                    .child(display_name),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(p.card_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_secondary))
                                    .child(format!("{fmt_badge} · {size_label}")),
                            ),
                    )
                    .when_some(browser_preview_path, |el, local_path| {
                        el.child(
                            div()
                                .id("btn-doc-sheet-browser")
                                .h(px(26.))
                                .px_2p5()
                                .rounded_lg()
                                .cursor_pointer()
                                .bg(rgb(p.accent_bg))
                                .hover(|s| s.opacity(0.9))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.accent_fg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(url) = register_local_preview_file(&local_path) {
                                        let _ = this.state.open_browser_in_new_tab(url);
                                        this.sync_browser_url_input_from_state(window, cx);
                                        cx.notify();
                                    }
                                }))
                                .child(lucide(IconName::Globe, 12., p.accent_fg))
                                .child(match lang {
                                    Language::ZhCn => "内置浏览器高保真查看",
                                    Language::English => "High-Fidelity Browser View",
                                }),
                        )
                    }),
            )
            .child(div().px_10().py_8().text_color(rgb(p.text_primary)).child(self.render_rich_markdown(
                SharedString::from(format!("file-doc-sheet-{}", prev.rel_path)),
                content.to_owned(),
                false,
                p,
                cx,
            )));

        div().w_full().min_h_full().bg(desk_bg).p_6().pr_8().child(sheet).into_any_element()
    }

    pub(super) fn render_csv_table_view(&self, text: &str, delim: char, p: NeutralPalette) -> AnyElement
    {
        let rows = parse_delimited_table(text, delim);
        div()
            .w_full()
            .p_4()
            .pr_6()
            .child(render_styled_data_table(&rows, p, self.state.language))
            .into_any_element()
    }

    pub(super) fn render_image_preview_view(&self, arc_img: std::sync::Arc<Image>, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let zoom = (self.file_image_zoom * 100.0).round().clamp(25.0, 400.0) / 100.0;
        let is_fit = (zoom - 1.0).abs() < 0.01;
        let img_el: AnyElement = if is_fit {
            img(arc_img).max_w_full().object_fit(ObjectFit::Contain).into_any_element()
        } else {
            img(arc_img).w(px(640.0 * zoom)).object_fit(ObjectFit::Contain).into_any_element()
        };

        div()
            .w_full()
            .p_4()
            .pr_6()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("file-img-zoom-out")
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_image_zoom = (this.file_image_zoom - 0.25).clamp(0.25, 4.0);
                                cx.notify();
                            }))
                            .child(lucide(IconName::ZoomOut, 12., p.text_primary)),
                    )
                    .child(
                        div()
                            .id("file-img-zoom-reset")
                            .h(px(24.))
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_image_zoom = 1.0;
                                cx.notify();
                            }))
                            .child(if is_fit {
                                match lang {
                                    Language::ZhCn => "适应".into(),
                                    Language::English => "Fit".into(),
                                }
                            } else {
                                format!("{}%", (zoom * 100.0).round() as u32)
                            }),
                    )
                    .child(
                        div()
                            .id("file-img-zoom-in")
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.file_image_zoom = (this.file_image_zoom + 0.25).clamp(0.25, 4.0);
                                cx.notify();
                            }))
                            .child(lucide(IconName::ZoomIn, 12., p.text_primary)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .justify_center()
                    .child(img_el),
            )
            .into_any_element()
    }
}
