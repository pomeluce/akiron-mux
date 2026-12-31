//! Right Sidebar → Files left-pane content viewer: editorial Document sheets, XLSX/CSV grids,
//! PPTX slide cards, syntax-highlighted code, zoomable images, and 1-click Browser view (`#5`, `2d`, `#28`).

use akmux_protocol::{WorkspaceFileContentKind, WorkspaceFileGitStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor, GutterStyle};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::doc_viewer::file_header_icon;
use super::local_preview_server::register_local_preview_file;
use super::open_path_in_system_app;
use super::table_viewer::is_tabular_text_file;
use crate::i18n::{self, Language};
use crate::theme::{self, NeutralPalette};
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

pub(in crate::ui) fn is_markdown_file(rel_path: &str, language: Option<&str>) -> bool
{
    if language.is_some_and(|l| matches!(l.trim().to_ascii_lowercase().as_str(), "markdown" | "md" | "mdx")) {
        return true;
    }
    let lower = rel_path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".mdx")
}

/// Resolves the `syntect` language token for the read-only line-numbered file viewer.
pub(in crate::ui) fn resolve_preview_editor_language(rel_path: &str, language: Option<&str>) -> String
{
    if let Some(lang) = language.map(str::trim).filter(|s| !s.is_empty()) {
        return lang.to_ascii_lowercase();
    }
    if let Some(ext) = std::path::Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::trim)
        .filter(|e| !e.is_empty() && e.len() <= 16 && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '#'))
    {
        return ext.to_ascii_lowercase();
    }
    "plaintext".to_owned()
}

fn format_bytes(bytes: u64) -> String
{
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_file_preview_pane(&self, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let code_px = f32::from(self.state.preferences.code_font_size_px).clamp(10.0, 20.0);
        let mono_font = self.effective_code_font_family();

        if let Some(loading_rel) = self.file_preview_loading_path.as_deref() {
            return self.render_file_preview_loading(loading_rel, p);
        }

        match self.state.workspace_file_preview.as_ref() {
            Some(prev) => {
                let rel = prev.rel_path.clone();
                let rel_cite = rel.clone();
                let rel_diff = rel.clone();
                let is_external = prev.is_external;
                let doc_fmt = prev.document_format.clone();
                let is_local_host = self.state.active_host_info().is_some_and(|h| h.kind == akmux_protocol::HostKind::Local);
                let open_sys_path = prev.full_path.clone().filter(|_| is_local_host);
                let browser_preview_path = open_sys_path.clone().filter(|_| matches!(doc_fmt.as_deref(), Some("pdf" | "html")));
                let display_name = if is_external {
                    std::path::Path::new(&rel).file_name().and_then(|n| n.to_str()).unwrap_or(&rel).to_owned()
                } else {
                    rel.clone()
                };
                let text_copy = prev.text.clone().unwrap_or_default();
                let has_git_change = !is_external && prev.git_status != WorkspaceFileGitStatus::None;
                let is_svg = prev.kind == WorkspaceFileContentKind::Image && prev.mime_type.as_deref() == Some("image/svg+xml");
                let is_markdown = is_markdown_file(&rel, prev.language.as_deref());
                let tabular_delim = (prev.kind == WorkspaceFileContentKind::Text).then(|| is_tabular_text_file(&rel)).flatten();
                let has_visual_pages = prev.kind == WorkspaceFileContentKind::Document && !self.cached_file_doc_pages.is_empty();
                let supports_source_toggle = is_markdown || is_svg || tabular_delim.is_some() || has_visual_pages;
                let show_md_source = self.state.files_markdown_source_mode;
                let preview_scrollbar = self.render_vertical_scrollbar("files-preview", &self.files_preview_scroll_handle, p, cx);
                let hdr_icon = file_header_icon(prev.kind, doc_fmt.as_deref(), tabular_delim.is_some());
                let size_str = format_bytes(prev.size_bytes);

                let render_code_editor = |mono: String| -> AnyElement {
                    let code_surface = theme::resolve_code_block_theme(self.state.preferences.code_block_theme, p.is_dark);
                    let gutter_style = GutterStyle::default()
                        .with_gap(px(14.))
                        .with_line_number_color(Hsla::from(rgb(code_surface.muted_fg)).opacity(0.68))
                        .with_active_line_number_color(Hsla::from(rgb(code_surface.fg)))
                        .with_line_number_font_family(SharedString::from(mono.clone()))
                        .with_line_number_font_size(px((code_px - 1.0).max(10.0)));
                    div()
                        .id("file-preview-code-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .bg(rgb(code_surface.bg))
                        .child(
                            Editor::new(&self.file_preview_editor)
                                .readonly(true)
                                .appearance(false)
                                .bordered(false)
                                .h(relative(1.))
                                .size_full()
                                .font_family(SharedString::from(mono))
                                .text_size(px(code_px))
                                .text_color(rgb(code_surface.fg))
                                .gutter_style(gutter_style),
                        )
                        .into_any_element()
                };

                let wrap_scrollable = |id: &'static str, content_el: AnyElement, sb: Option<AnyElement>| -> AnyElement {
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id(id)
                                .track_scroll(&self.files_preview_scroll_handle)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(content_el),
                        )
                        .when_some(sb, |el, bar| el.child(bar))
                        .into_any_element()
                };

                let body: AnyElement = match prev.kind {
                    WorkspaceFileContentKind::Text => {
                        let content = prev.text.as_deref().unwrap_or("");
                        if is_markdown && !show_md_source {
                            let sheet = div().w_full().p_5().pr_6().child(
                                div()
                                    .w_full()
                                    .max_w(px(820.))
                                    .mx_auto()
                                    .px_7()
                                    .py_6()
                                    .rounded_xl()
                                    .bg(rgb(p.card_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .shadow_sm()
                                    .text_color(rgb(p.text_primary))
                                    .child(self.render_rich_markdown(SharedString::from(format!("file-md-preview-{rel}")), content.to_owned(), false, p, cx)),
                            );
                            wrap_scrollable("file-preview-md-scroll", sheet.into_any_element(), preview_scrollbar)
                        } else if let Some(delim) = tabular_delim.filter(|_| !show_md_source) {
                            let tbl = self.render_csv_table_view(content, delim, p);
                            wrap_scrollable("file-preview-csv-scroll", tbl, preview_scrollbar)
                        } else {
                            render_code_editor(mono_font)
                        }
                    }
                    WorkspaceFileContentKind::Document => {
                        let doc_el = self.render_document_preview_view(prev, browser_preview_path.clone(), size_str.clone(), p, cx);
                        wrap_scrollable("file-preview-doc-scroll", doc_el, preview_scrollbar)
                    }
                    WorkspaceFileContentKind::Image => {
                        if is_svg && show_md_source {
                            render_code_editor(mono_font)
                        } else if let Some(arc_img) = self.cached_file_image.clone() {
                            let img_el = self.render_image_preview_view(arc_img, p, cx);
                            wrap_scrollable("file-preview-img-scroll", img_el, preview_scrollbar)
                        } else {
                            div()
                                .p_4()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .child(match lang {
                                    Language::ZhCn => "无法预览此图片",
                                    Language::English => "Image preview unavailable",
                                })
                                .into_any_element()
                        }
                    }
                    WorkspaceFileContentKind::Binary => div()
                        .p_4()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(match lang {
                            Language::ZhCn => format!("二进制文件（{size_str}）— 安全起见已禁用文本预览，可点击右上角用系统默认应用打开。"),
                            Language::English => format!("Binary file ({size_str}) — text preview disabled; use Open to launch with system app."),
                        })
                        .into_any_element(),
                    WorkspaceFileContentKind::TooLarge => div()
                        .p_4()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(match lang {
                            Language::ZhCn => format!("文件超过预览大小上限（{size_str}）。"),
                            Language::English => format!("File exceeds preview size limit ({size_str})."),
                        })
                        .into_any_element(),
                };

                let (preview_tab_label, source_tab_label) = match (has_visual_pages, tabular_delim.is_some(), lang) {
                    (true, _, Language::ZhCn) => ("页面", "文本"),
                    (true, _, Language::English) => ("Pages", "Text"),
                    (false, true, Language::ZhCn) => ("表格", "源码"),
                    (false, true, Language::English) => ("Table", "Source"),
                    (false, false, Language::ZhCn) => ("预览", "源码"),
                    (false, false, Language::English) => ("Preview", "Source"),
                };

                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(rgb(p.canvas_bg))
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(lucide(hdr_icon, 13., p.text_secondary))
                                    .when(is_external, |el| {
                                        el.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(rgb(p.inline_code_bg))
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_secondary))
                                                .child(match lang {
                                                    Language::ZhCn => "外部",
                                                    Language::English => "Ext",
                                                }),
                                        )
                                    })
                                    .when_some(doc_fmt, |el, fmt| {
                                        el.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(rgb(p.inline_code_bg))
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_secondary))
                                                .child(fmt.to_ascii_uppercase()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text_primary))
                                            .truncate()
                                            .child(if prev.line_count > 0 {
                                                format!("{display_name} ({}L)", prev.line_count)
                                            } else {
                                                format!("{display_name} ({size_str})")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .when(supports_source_toggle, |el| {
                                        let seg_tab = |id: &'static str, active: bool, lbl: &'static str, target: bool| {
                                            div()
                                                .id(id)
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(if active { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                                .text_size(px(11.))
                                                .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                                .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.state.files_markdown_source_mode = target;
                                                    cx.notify();
                                                }))
                                                .child(lbl)
                                        };
                                        el.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .p(px(2.))
                                                .rounded_lg()
                                                .bg(rgb(p.sidebar_bg))
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .child(seg_tab("btn-file-md-preview", !show_md_source, preview_tab_label, false))
                                                .child(seg_tab("btn-file-md-source", show_md_source, source_tab_label, true)),
                                        )
                                    })
                                    .when_some(browser_preview_path, |el, bp| {
                                        el.child(
                                            div()
                                                .id("btn-file-preview-browser")
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(rgb(p.secondary_btn_bg))
                                                .border_1()
                                                .border_color(rgb(p.secondary_btn_border))
                                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .text_color(rgb(p.secondary_btn_fg))
                                                .text_xs()
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    if let Some(url) = register_local_preview_file(&bp) {
                                                        let _ = this.state.open_browser_in_new_tab(url);
                                                        this.sync_browser_url_input_from_state(window, cx);
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(lucide(IconName::Globe, 12., p.secondary_btn_fg))
                                                .child(match lang {
                                                    Language::ZhCn => "浏览器预览",
                                                    Language::English => "Browser",
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("btn-file-cite")
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(rgb(p.secondary_btn_bg))
                                            .border_1()
                                            .border_color(rgb(p.secondary_btn_border))
                                            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                            .text_color(rgb(p.secondary_btn_fg))
                                            .text_xs()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let token = format!("@{rel_cite} ");
                                                let cur = this.composer_input.read(cx).value().to_string();
                                                if !cur.contains(token.trim()) {
                                                    let insert_text = if cur.is_empty() || cur.ends_with(char::is_whitespace) {
                                                        token
                                                    } else {
                                                        format!(" {token}")
                                                    };
                                                    this.composer_input.update(cx, |ta, cx| {
                                                        ta.insert(&insert_text, window, cx);
                                                        ta.focus(window, cx);
                                                    });
                                                }
                                                this.state.cite_file_in_composer(&rel_cite);
                                                cx.notify();
                                            }))
                                            .child(i18n::text(lang, "inspector.cite_in_chat")),
                                    )
                                    .when(!text_copy.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .id("btn-file-copy")
                                                .p_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.copy_to_clipboard(text_copy.clone(), copied_msg, cx);
                                                }))
                                                .child(lucide(IconName::Copy, 12., p.text_primary)),
                                        )
                                    })
                                    .when_some(open_sys_path, |el, sys_path| {
                                        el.child(
                                            div()
                                                .id("btn-file-open-system")
                                                .p_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                                .on_click(cx.listener(move |_, _, _, _| {
                                                    open_path_in_system_app(&sys_path);
                                                }))
                                                .child(lucide(IconName::ExternalLink, 12., p.text_primary)),
                                        )
                                    })
                                    .when(has_git_change, |el| {
                                        el.child(
                                            div()
                                                .id("btn-file-view-diff")
                                                .p_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.state.open_changes_for_file(Some(rel_diff.clone()));
                                                    cx.notify();
                                                }))
                                                .child(lucide(IconName::Diff, 12., p.text_primary)),
                                        )
                                    }),
                            ),
                    )
                    .child(body)
                    .into_any_element()
            }
            None => div()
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
                .child(lucide(IconName::FileText, 24., p.text_secondary))
                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "right.files_pick_hint")))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests
{
    use super::{is_markdown_file, resolve_preview_editor_language};

    #[test]
    fn resolves_markdown_and_editor_languages_for_file_preview()
    {
        assert!(is_markdown_file("README.md", None));
        assert!(is_markdown_file("docs/guide.MDX", None));
        assert!(is_markdown_file("notes", Some("markdown")));
        assert!(!is_markdown_file("flake.nix", Some("nix")));

        assert_eq!(resolve_preview_editor_language("flake.nix", Some("nix")), "nix");
        assert_eq!(resolve_preview_editor_language("src/lib.rs", None), "rs");
        assert_eq!(resolve_preview_editor_language("LICENSE", None), "plaintext");
        assert_eq!(resolve_preview_editor_language("Makefile", Some("  Makefile ")), "makefile");
    }
}
