//! Shared Markdown renderer, code/terminal font resolution, and workspace link routing (`#3`, `#9`, `#12`, `#13`, `#14`, `#15`).

use akmux_protocol::UrlOpenTarget;
use gpui_kit::assets::IconName;
use gpui_kit::component::text::{MarkdownExtensions, TextView, TextViewStyle};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{icons, AkironMuxApp};
use crate::i18n;
use crate::markdown_links::{normalize_markdown_file_links, parse_clicked_link_target, ParsedLinkTarget};
use crate::state::{InspectorTab, ToastLevel};
use crate::theme::{self, NeutralPalette};

impl AkironMuxApp
{
    pub fn palette(&self) -> NeutralPalette
    {
        NeutralPalette::resolve_with_prefs(&self.state.preferences)
    }

    /// Effective monospace / Nerd Font family (`#13`, `#24`): user override or best detected Maple Mono NF.
    pub(in crate::ui) fn effective_code_font_family(&self) -> String
    {
        let custom = self.state.preferences.code_font_family.trim();
        if !custom.is_empty() {
            custom.to_owned()
        } else {
            self.resolved_mono_font.clone()
        }
    }

    /// Effective PTY Terminal font family (`#7`): optional dedicated terminal font, defaulting strictly to Code font.
    pub(in crate::ui) fn effective_terminal_font_family(&self) -> String
    {
        let custom = self.state.preferences.terminal_font_family.trim();
        if !custom.is_empty() {
            custom.to_owned()
        } else {
            self.effective_code_font_family()
        }
    }

    /// Shared Markdown `TextView` builder styled to match ChatGPT Light/Dark & configurable code block themes (`#3`, `#9`, `#14`, `#15`):
    /// - Generous padding (`px(18)`, `pt(38)`, `pb(18)`) so code never crowds border or language/copy header
    /// - Configurable syntax highlight palette (`CodeBlockTheme`) & matching code block surface
    /// - Top-right language badge + Copy Code button via `code_block_actions`
    /// - Full-height inline code pills with configured Nerd/Code font
    /// - Intercepts `file://` & project-relative file links to open directly inside Right Sidebar → Files,
    ///   and routes web/local HTTP(S) links according to Browser Settings (`BuiltIn` vs `System`).
    pub(in crate::ui) fn render_markdown_view(&self, id: SharedString, markdown: String, p: NeutralPalette, cx: &Context<Self>) -> TextView
    {
        let lang = self.state.language;
        let mono = self.effective_code_font_family();
        let code_surface = theme::resolve_code_block_theme(self.state.preferences.code_block_theme, p.is_dark);
        let code_block = StyleRefinement::default()
            .bg(rgb(code_surface.bg))
            .text_color(rgb(code_surface.fg))
            .border_1()
            .border_color(rgb(code_surface.border))
            .rounded(px(12.))
            .px(px(18.))
            .pt(px(38.))
            .pb(px(18.))
            .font_family(SharedString::from(mono.clone()));

        let mut tv_style = TextViewStyle::default().paragraph_gap(rems(0.65)).code_block(code_block);
        tv_style.highlight_theme = code_surface.highlight_theme.clone();
        tv_style.is_dark = code_surface.is_dark;

        let inline_style = StyleRefinement::default()
            .bg(rgb(p.inline_code_bg))
            .text_color(rgb(p.text_primary))
            .rounded(px(5.))
            .px(px(5.))
            .py(px(1.5))
            .font_family(SharedString::from(mono));

        let blockquote_style = StyleRefinement::default()
            .border_l_2()
            .border_color(rgb(p.border_strong))
            .pl(px(12.))
            .text_color(rgb(p.text_secondary));

        let weak_link = cx.entity().downgrade();
        let weak_copy = cx.entity().downgrade();
        let copy_label = i18n::text(lang, "code.copy");
        let copied_toast = i18n::text(lang, "toast.copied");
        let badge_bg = code_surface.badge_bg;
        let muted_fg = code_surface.muted_fg;
        let fg_col = code_surface.fg;
        let border_col = code_surface.border;

        let normalized = normalize_markdown_file_links(&markdown);

        TextView::markdown(id, normalized)
            .markdown_extensions(MarkdownExtensions::default().raw_html(false))
            .selectable(true)
            .style(tv_style)
            .inline_code_style(inline_style)
            .blockquote_style(blockquote_style)
            .code_block_actions(move |block, _window, _cx| {
                let code_text = block.code().to_string();
                let lang_name = block.lang().map(|l| l.to_string()).filter(|l| !l.trim().is_empty());
                let weak_btn = weak_copy.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .when_some(lang_name, |el, l| {
                        el.child(div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(rgb(muted_fg)).child(l))
                    })
                    .child(
                        div()
                            .id("copy-code-btn")
                            .h(px(22.))
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(badge_bg))
                            .border_1()
                            .border_color(rgb(border_col))
                            .hover(move |s| s.text_color(rgb(fg_col)))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(rgb(muted_fg))
                            .on_click(move |_, _window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(code_text.clone()));
                                let _ = weak_btn.update(cx, |this, cx| {
                                    this.state.push_toast(ToastLevel::Success, copied_toast);
                                    cx.notify();
                                });
                            })
                            .child(icons::lucide(IconName::Copy, 11., muted_fg))
                            .child(copy_label),
                    )
            })
            .on_link_click(move |url, _ev, _window, cx| {
                let target = url.to_string();
                let _ = weak_link.update(cx, |this, cx| {
                    this.handle_markdown_link_click(&target, cx);
                });
            })
    }

    /// Intercepts clicked links in chat messages (`#1`, `#9`, `#12`):
    /// - Workspace `file://` or relative file paths open inside Right Sidebar → Files (never OS browser)
    /// - Web & localhost HTTP(S) links follow Browser Settings (`browser_web_url_target` / `browser_local_url_target`).
    pub(in crate::ui) fn handle_markdown_link_click(&mut self, raw_url: &str, cx: &mut Context<Self>)
    {
        let norm_path = match parse_clicked_link_target(raw_url) {
            ParsedLinkTarget::Web { url, is_local } => {
                let target = if is_local {
                    self.state.host_workspace_settings.browser_local_url_target
                } else {
                    self.state.host_workspace_settings.browser_web_url_target
                };
                match target {
                    UrlOpenTarget::BuiltIn => {
                        let _ = self.state.open_browser_in_new_tab(url);
                        cx.notify();
                    }
                    UrlOpenTarget::System => cx.open_url(&url),
                }
                return;
            }
            ParsedLinkTarget::Mailto(url) => {
                cx.open_url(&url);
                return;
            }
            ParsedLinkTarget::Ignored => return,
            ParsedLinkTarget::FilePath { path, .. } => path,
        };

        if norm_path.split('/').any(|seg| seg == "..") {
            let msg = match self.state.language {
                i18n::Language::ZhCn => "已拒绝越界相对路径链接",
                i18n::Language::English => "Blocked out-of-workspace relative link",
            };
            self.state.push_toast(ToastLevel::Warning, msg);
            cx.notify();
            return;
        }

        let is_local_host = self.state.active_host_info().is_none_or(|h| h.kind == akmux_protocol::HostKind::Local);
        let canon_target = if is_local_host { canonicalize_slash_path(&norm_path) } else { None };
        let active_cwd = self.state.active_cwd().unwrap_or_default().replace('\\', "/");

        if let Some(rel) = relative_under_root(&norm_path, canon_target.as_deref(), &active_cwd, is_local_host) {
            self.open_rel_file_in_active_workspace(&rel, cx);
            return;
        }
        if !norm_path.starts_with('/') && !(norm_path.len() >= 2 && norm_path.as_bytes()[1] == b':') {
            let rel = norm_path.trim_start_matches("./").to_owned();
            if is_safe_rel_path(&rel) {
                self.open_rel_file_in_active_workspace(&rel, cx);
                return;
            }
        }

        // Check registered Projects, managed Worktrees, and enabled Agent Thread workspaces (longest matching root wins).
        let mut candidate_roots: Vec<String> = Vec::new();
        for pr in &self.state.projects {
            if !pr.root_path.trim().is_empty() {
                candidate_roots.push(pr.root_path.clone());
            }
        }
        for wt in &self.state.managed_worktrees {
            if !wt.path.trim().is_empty() {
                candidate_roots.push(wt.path.clone());
            }
        }
        for th in &self.state.threads {
            if !th.cwd.trim().is_empty() {
                candidate_roots.push(th.cwd.clone());
            }
        }
        candidate_roots.sort_by_key(|r| std::cmp::Reverse(r.len()));
        candidate_roots.dedup();

        for root in candidate_roots {
            if let Some(rel) = relative_under_root(&norm_path, canon_target.as_deref(), &root.replace('\\', "/"), is_local_host) {
                let _ = self.state.open_right_tool(InspectorTab::Files);
                if crate::ui::inspector::files::page_viewer::is_rich_document_rel_path(&rel) {
                    self.open_workspace_file_in_cwd_smart(root, rel, cx);
                    return;
                }
                if self.state.open_workspace_file_in_cwd(&root, &rel).is_ok() {
                    cx.notify();
                    return;
                }
            }
        }

        // External readable host file outside connected projects (`#3`, `#12`, `#43`):
        // open directly in the Inspector preview pane while keeping the file tree on the active project.
        let is_abs_or_home = norm_path.starts_with('/') || norm_path.starts_with("~/") || (norm_path.len() >= 2 && norm_path.as_bytes()[1] == b':');
        if is_abs_or_home {
            let _ = self.state.open_right_tool(InspectorTab::Files);
            if crate::ui::inspector::files::page_viewer::is_rich_document_rel_path(&norm_path) {
                self.open_external_host_file_smart(norm_path, cx);
                return;
            }
            if self.state.open_external_host_file(&norm_path).is_ok() {
                cx.notify();
                return;
            }
        }

        let msg = match self.state.language {
            i18n::Language::ZhCn => format!("无法打开外部文件：{norm_path}"),
            i18n::Language::English => format!("Unable to open external file: {norm_path}"),
        };
        self.state.push_toast(ToastLevel::Info, msg);
        cx.notify();
    }

    fn open_rel_file_in_active_workspace(&mut self, rel_candidate: &str, cx: &mut Context<Self>)
    {
        if !is_safe_rel_path(rel_candidate) {
            return;
        }
        let _ = self.state.open_right_tool(InspectorTab::Files);
        let mut acc = String::new();
        let parts: Vec<&str> = rel_candidate.split('/').collect();
        if parts.len() > 1 {
            for seg in &parts[..parts.len() - 1] {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(seg);
                if !self.state.workspace_expanded_dirs.contains(&acc) {
                    let _ = self.state.toggle_workspace_dir_expand(&acc);
                }
            }
        }
        self.open_workspace_file_smart(rel_candidate.to_owned(), cx);
    }
}

fn is_safe_rel_path(rel: &str) -> bool
{
    !rel.is_empty() && !rel.split('/').any(|seg| seg == ".." || seg == "." || seg.is_empty())
}

fn relative_under_root(norm_path: &str, canon_target: Option<&str>, root: &str, allow_local_fs: bool) -> Option<String>
{
    let root_trim = root.trim_end_matches('/');
    if root_trim.is_empty() {
        return None;
    }
    if let Some(rel) = strip_root_prefix(norm_path, root_trim) {
        return Some(rel);
    }
    if !allow_local_fs {
        return None;
    }
    let canon_root = canonicalize_slash_path(root_trim);
    if let (Some(ct), Some(cr)) = (canon_target, canon_root.as_deref()) {
        return strip_root_prefix(ct, cr.trim_end_matches('/'));
    }
    None
}

fn canonicalize_slash_path(raw: &str) -> Option<String>
{
    let canon = std::fs::canonicalize(raw).ok()?;
    let slash = canon.to_string_lossy().replace('\\', "/");
    if let Some(rest) = slash.strip_prefix("//?/") {
        if let Some(unc) = rest.strip_prefix("UNC/").or_else(|| rest.strip_prefix("unc/")) {
            return Some(format!("//{unc}"));
        }
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' {
            return Some(rest.to_owned());
        }
    }
    Some(slash)
}

fn is_windows_slash_path(s: &str) -> bool
{
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || s.starts_with("//")
}

fn strip_root_prefix(path: &str, root_trim: &str) -> Option<String>
{
    let rest = if is_windows_slash_path(path) && is_windows_slash_path(root_trim) {
        if path.len() >= root_trim.len() && path.is_char_boundary(root_trim.len()) && path[..root_trim.len()].eq_ignore_ascii_case(root_trim) {
            &path[root_trim.len()..]
        } else {
            return None;
        }
    } else {
        path.strip_prefix(root_trim)?
    };
    if !rest.starts_with('/') {
        return None;
    }
    let rel = rest.trim_start_matches('/').to_owned();
    is_safe_rel_path(&rel).then_some(rel)
}
