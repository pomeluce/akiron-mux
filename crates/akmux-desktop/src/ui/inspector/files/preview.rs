//! Right Sidebar → Files left-pane content viewer (Markdown preview/source, syntax-highlighted code, images, `#5`, `2d`).

use akmux_protocol::{WorkspaceFileContentKind, WorkspaceFileGitStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor, GutterStyle};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::open_path_in_system_app;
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

        match self.state.workspace_file_preview.as_ref() {
            Some(prev) => {
                let rel = prev.rel_path.clone();
                let rel_cite = rel.clone();
                let rel_diff = rel.clone();
                let is_external = prev.is_external;
                let doc_fmt = prev.document_format.clone();
                let open_sys_path = prev
                    .full_path
                    .clone()
                    .filter(|_| self.state.active_host_info().is_some_and(|h| h.kind == akmux_protocol::HostKind::Local));
                let display_name = if is_external {
                    std::path::Path::new(&rel).file_name().and_then(|n| n.to_str()).unwrap_or(&rel).to_owned()
                } else {
                    rel.clone()
                };
                let text_copy = prev.text.clone().unwrap_or_default();
                let has_git_change = !is_external && prev.git_status != WorkspaceFileGitStatus::None;
                let is_svg = prev.kind == WorkspaceFileContentKind::Image && prev.mime_type.as_deref() == Some("image/svg+xml");
                let is_markdown = is_markdown_file(&rel, prev.language.as_deref());
                let supports_source_toggle = is_markdown || is_svg;
                let show_md_source = self.state.files_markdown_source_mode;
                let preview_scrollbar = self.render_vertical_scrollbar("files-preview", &self.files_preview_scroll_handle, p, cx);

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

                let body: AnyElement = match prev.kind {
                    WorkspaceFileContentKind::Text => {
                        let content = prev.text.as_deref().unwrap_or("");
                        if is_markdown && !show_md_source {
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("file-preview-md-scroll")
                                        .track_scroll(&self.files_preview_scroll_handle)
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .p_5()
                                        .pr_6()
                                        .text_color(rgb(p.text_primary))
                                        .child(self.render_rich_markdown(SharedString::from(format!("file-md-preview-{rel}")), content.to_owned(), false, p, cx)),
                                )
                                .when_some(preview_scrollbar, |el, sb| el.child(sb))
                                .into_any_element()
                        } else {
                            render_code_editor(mono_font)
                        }
                    }
                    WorkspaceFileContentKind::Document => {
                        let content = prev.text.as_deref().unwrap_or("");
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("file-preview-doc-scroll")
                                    .track_scroll(&self.files_preview_scroll_handle)
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p_5()
                                    .pr_6()
                                    .text_color(rgb(p.text_primary))
                                    .child(self.render_rich_markdown(SharedString::from(format!("file-doc-preview-{rel}")), content.to_owned(), false, p, cx)),
                            )
                            .when_some(preview_scrollbar, |el, sb| el.child(sb))
                            .into_any_element()
                    }
                    WorkspaceFileContentKind::Image => {
                        if is_svg && show_md_source {
                            render_code_editor(mono_font)
                        } else if let Some(arc_img) = self.cached_file_image.clone() {
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("file-preview-img-scroll")
                                        .track_scroll(&self.files_preview_scroll_handle)
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .p_4()
                                        .pr_6()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .child(img(arc_img).max_w_full().object_fit(ObjectFit::Contain)),
                                )
                                .when_some(preview_scrollbar, |el, sb| el.child(sb))
                                .into_any_element()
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
                            Language::ZhCn => format!("二进制文件（{}）— 安全起见已禁用文本预览，可点击右上角用系统默认应用打开。", format_bytes(prev.size_bytes)),
                            Language::English => format!(
                                "Binary file ({}) — text preview disabled; use Open to launch with system app.",
                                format_bytes(prev.size_bytes)
                            ),
                        })
                        .into_any_element(),
                    WorkspaceFileContentKind::TooLarge => div()
                        .p_4()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(match lang {
                            Language::ZhCn => format!("文件超过预览大小上限（{}）。", format_bytes(prev.size_bytes)),
                            Language::English => format!("File exceeds preview size limit ({}).", format_bytes(prev.size_bytes)),
                        })
                        .into_any_element(),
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
                                    .child(lucide(IconName::FileText, 13., p.text_secondary))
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
                                                format!("{display_name} ({})", format_bytes(prev.size_bytes))
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    // Markdown / SVG Preview vs Source segmented toggle (`#5`, `#13`)
                                    .when(supports_source_toggle, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .p(px(2.))
                                                .rounded_lg()
                                                .bg(rgb(p.sidebar_bg))
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .child(
                                                    div()
                                                        .id("btn-file-md-preview")
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .cursor_pointer()
                                                        .bg(if !show_md_source { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                                        .text_size(px(11.))
                                                        .font_weight(if !show_md_source { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                                        .text_color(if !show_md_source { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.state.files_markdown_source_mode = false;
                                                            cx.notify();
                                                        }))
                                                        .child(match lang {
                                                            Language::ZhCn => "预览",
                                                            Language::English => "Preview",
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .id("btn-file-md-source")
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .cursor_pointer()
                                                        .bg(if show_md_source { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                                        .text_size(px(11.))
                                                        .font_weight(if show_md_source { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                                        .text_color(if show_md_source { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.state.files_markdown_source_mode = true;
                                                            cx.notify();
                                                        }))
                                                        .child(match lang {
                                                            Language::ZhCn => "源码",
                                                            Language::English => "Source",
                                                        }),
                                                ),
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
