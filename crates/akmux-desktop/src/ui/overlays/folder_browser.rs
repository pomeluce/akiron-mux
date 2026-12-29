//! Unified ChatGPT-style Built-in Cross-Host Folder Browser Modal (`#8`).
//!
//! Works identically across Local, WSL, SSH, and Remote E2EE hosts via the daemon's
//! `BrowseHostDirectories` RPC — never delegates to OS native file managers.

use akmux_protocol::HostDirEntry;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::HostBrowserPurpose;
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Opens the unified built-in Cross-Host Folder Browser modal for adding a Project (never OS native file dialog, `#8`, `#10`).
    pub(in crate::ui) fn open_add_project_folder_browser(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        self.open_host_browser(HostBrowserPurpose::AddProject, Vec::new(), window, cx);
    }

    /// Opens the unified built-in Cross-Host Folder/File Browser modal for any purpose (`#10`, `#12`, `#17`).
    pub(in crate::ui) fn open_host_browser(&mut self, purpose: HostBrowserPurpose, extensions: Vec<String>, window: &mut Window, cx: &mut Context<Self>)
    {
        self.state.folder_browser_purpose = purpose.clone();
        if extensions.is_empty() {
            let _ = self.state.browse_host_directories(None);
        } else {
            let _ = self.state.browse_host_files(None, extensions);
        }
        let cur = self.state.folder_browser_path.clone();
        self.project_path_input.update(cx, |i, cx| i.set_value(cur, window, cx));
        self.project_alias_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.folder_filter_input.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        self.active_overlay = ActiveOverlay::AddProjectModal;
        cx.notify();
    }

    fn refresh_host_browser_at(&mut self, target: Option<String>, window: &mut Window, cx: &mut Context<Self>)
    {
        let exts = self.state.folder_browser_file_extensions.clone();
        if matches!(
            self.state.folder_browser_purpose,
            HostBrowserPurpose::SkillImportZip | HostBrowserPurpose::BrowserExtensionPackage
        ) {
            let _ = self.state.browse_host_files(target, exts);
        } else {
            let _ = self.state.browse_host_directories(target);
        }
        let next = self.state.folder_browser_path.clone();
        self.project_path_input.update(cx, |i, cx| i.set_value(next, window, cx));
        self.folder_filter_input.update(cx, |i, cx| i.set_value("", window, cx));
    }

    pub(super) fn overlay_add_project(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let purpose = self.state.folder_browser_purpose.clone();
        let is_file_mode = matches!(purpose, HostBrowserPurpose::SkillImportZip | HostBrowserPurpose::BrowserExtensionPackage);
        let host_label = i18n::host_display_name(lang, self.state.active_host_info());
        let cur_path = self.state.folder_browser_path.clone();
        let parent_opt = self.state.folder_browser_parent.clone();
        let selected_path = self.state.folder_browser_selected.clone();
        let effective_target = selected_path.clone().unwrap_or_else(|| cur_path.clone());
        let filter_q = self.folder_filter_input.read(cx).value().trim().to_ascii_lowercase();
        let show_hidden = self.state.folder_browser_include_hidden;

        // Interactive breadcrumb segments for quick upward jumping (POSIX `/` & Windows `C:\`)
        let mut crumbs = div().flex().items_center().flex_wrap().gap_1().text_xs();
        let is_win_drive = cur_path.as_bytes().get(1) == Some(&b':') && cur_path.as_bytes()[0].is_ascii_alphabetic();
        let is_win_path = is_win_drive || cur_path.contains('\\');
        let sep_char = if is_win_path { '\\' } else { '/' };
        let sep_str = if is_win_path { "\\" } else { "/" };
        let mut accum = String::new();
        let trimmed = cur_path.trim_end_matches(['/', '\\']);
        let segments: Vec<&str> = if is_win_drive {
            let drive = &trimmed[..2];
            let drive_root = format!("{drive}\\");
            accum.push_str(drive);
            crumbs = crumbs.child(
                div()
                    .id("fb-crumb-root")
                    .px_1p5()
                    .py_0p5()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .text_color(rgb(p.text_secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.refresh_host_browser_at(Some(drive_root.clone()), window, cx);
                        cx.notify();
                    }))
                    .child(drive.to_owned()),
            );
            let rest = trimmed[2..].trim_start_matches(['/', '\\']);
            if !rest.is_empty() {
                crumbs = crumbs.child(div().text_color(rgb(p.text_secondary)).child("\\"));
            }
            rest.split(['/', '\\']).filter(|s| !s.is_empty()).collect()
        } else {
            if cur_path.starts_with('/') {
                crumbs = crumbs.child(
                    div()
                        .id("fb-crumb-root")
                        .px_1p5()
                        .py_0p5()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .text_color(rgb(p.text_secondary))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.refresh_host_browser_at(Some("/".into()), window, cx);
                            cx.notify();
                        }))
                        .child("/"),
                );
            }
            trimmed.split(['/', '\\']).filter(|s| !s.is_empty()).collect()
        };
        let start_seg = segments.len().saturating_sub(4);
        if start_seg > 0 {
            for s in &segments[..start_seg] {
                if cur_path.starts_with('/') || !accum.is_empty() {
                    accum.push(sep_char);
                }
                accum.push_str(s);
            }
            crumbs = crumbs.child(div().text_color(rgb(p.text_secondary)).child(format!("… {sep_str}")));
        }
        for (idx, seg) in segments.iter().enumerate().skip(start_seg) {
            if cur_path.starts_with('/') || !accum.is_empty() {
                accum.push(sep_char);
            }
            accum.push_str(seg);
            let jump = accum.clone();
            let is_last = idx + 1 == segments.len();
            crumbs = crumbs.child(
                div()
                    .id(SharedString::from(format!("fb-crumb-{idx}")))
                    .px_1p5()
                    .py_0p5()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .text_color(if is_last { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                    .font_weight(if is_last { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.refresh_host_browser_at(Some(jump.clone()), window, cx);
                        cx.notify();
                    }))
                    .child((*seg).to_owned()),
            );
            if !is_last {
                crumbs = crumbs.child(div().text_color(rgb(p.text_secondary)).child(sep_str));
            }
        }

        // Scrollable directory rows
        let filtered_entries: Vec<HostDirEntry> = self
            .state
            .folder_browser_entries
            .iter()
            .filter(|e| filter_q.is_empty() || e.name.to_ascii_lowercase().contains(&filter_q))
            .cloned()
            .collect();

        let mut dir_list = div()
            .id("fb-dir-scroll")
            .h(px(268.))
            .overflow_y_scroll()
            .p_1p5()
            .rounded_xl()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_0p5();

        if filtered_entries.is_empty() {
            dir_list = dir_list.child(
                div()
                    .py_10()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(i18n::text(lang, "folder.empty")),
            );
        } else {
            for (idx, entry) in filtered_entries.into_iter().enumerate() {
                let is_selected = selected_path.as_deref() == Some(entry.path.as_str());
                let is_dir = entry.is_dir;
                let path_sel = entry.path.clone();
                let path_enter = entry.path.clone();
                dir_list = dir_list.child(
                    div()
                        .id(SharedString::from(format!("fb-entry-{idx}")))
                        .h(px(34.))
                        .px_2p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .bg(if is_selected { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                            if is_dir && ev.click_count() >= 2 {
                                this.refresh_host_browser_at(Some(path_sel.clone()), window, cx);
                            } else {
                                this.state.folder_browser_selected = Some(path_sel.clone());
                                this.project_path_input.update(cx, |i, cx| i.set_value(path_sel.clone(), window, cx));
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icons::lucide(
                                    if is_dir { IconName::Folder } else { IconName::FileArchive },
                                    14.,
                                    if is_selected { p.text_primary } else { p.text_secondary },
                                ))
                                .child(div().flex_1().min_w_0().text_sm().text_color(rgb(p.text_primary)).truncate().child(entry.name))
                                .when(entry.is_git_repo, |el| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(rgb(p.card_bg))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(icons::lucide(IconName::GitBranch, 10., p.text_secondary))
                                            .child(div().text_size(px(10.)).text_color(rgb(p.text_secondary)).child("git")),
                                    )
                                }),
                        )
                        .when(is_dir, |el| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("fb-enter-{idx}")))
                                    .p_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.active_bg)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.refresh_host_browser_at(Some(path_enter.clone()), window, cx);
                                        cx.notify();
                                    }))
                                    .child(icons::lucide(IconName::ChevronRight, 13., p.text_secondary)),
                            )
                        }),
                );
            }
        }

        let heading = match (&purpose, lang) {
            (HostBrowserPurpose::AddProject, _) => i18n::text(lang, "folder.title"),
            (HostBrowserPurpose::SkillImportZip, Language::ZhCn) => "选择 Skill ZIP 压缩包",
            (HostBrowserPurpose::SkillImportZip, Language::English) => "Select Skill ZIP Archive",
            (HostBrowserPurpose::SkillImportFolder, Language::ZhCn) => "选择 Skill 文件夹",
            (HostBrowserPurpose::SkillImportFolder, Language::English) => "Select Skill Folder",
            (HostBrowserPurpose::BrowserExtensionPackage, Language::ZhCn) => "选择扩展程序 (.crx / .zip / 文件夹)",
            (HostBrowserPurpose::BrowserExtensionPackage, Language::English) => "Select Extension (.crx / .zip / Folder)",
            (HostBrowserPurpose::BrowserExtensionUnpacked, Language::ZhCn) => "加载已解压的扩展程序目录",
            (HostBrowserPurpose::BrowserExtensionUnpacked, Language::English) => "Load Unpacked Extension Directory",
            (HostBrowserPurpose::BrowserExtensionPackDir, Language::ZhCn) => "选择要打包的扩展程序目录",
            (HostBrowserPurpose::BrowserExtensionPackDir, Language::English) => "Select Extension Directory to Pack (.zip)",
            (HostBrowserPurpose::BrowserDownloadDir, Language::ZhCn) => "选择默认下载文件夹",
            (HostBrowserPurpose::BrowserDownloadDir, Language::English) => "Select Default Download Folder",
        };
        let title = format!("{heading} · {host_label}");
        let submit_label = match (&purpose, lang) {
            (HostBrowserPurpose::AddProject, _) => i18n::text(lang, "folder.select_this"),
            (_, Language::ZhCn) if is_file_mode => "选择此文件 / 文件夹",
            (_, Language::English) if is_file_mode => "Select File / Folder",
            (_, Language::ZhCn) => "确认选择",
            (_, Language::English) => "Confirm Selection",
        };
        let purpose_submit = purpose.clone();

        self.modal_box(600., &title, p, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id("fb-btn-home")
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .bg(rgb(p.secondary_btn_bg))
                                    .border_1()
                                    .border_color(rgb(p.secondary_btn_border))
                                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(rgb(p.secondary_btn_fg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh_host_browser_at(None, window, cx);
                                        cx.notify();
                                    }))
                                    .child(i18n::text(lang, "folder.home")),
                            )
                            .when_some(parent_opt, |el, par| {
                                el.child(
                                    div()
                                        .id("fb-btn-up")
                                        .h(px(28.))
                                        .px_2p5()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .bg(rgb(p.secondary_btn_bg))
                                        .border_1()
                                        .border_color(rgb(p.secondary_btn_border))
                                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(rgb(p.secondary_btn_fg))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.refresh_host_browser_at(Some(par.clone()), window, cx);
                                            cx.notify();
                                        }))
                                        .child(i18n::text(lang, "folder.up")),
                                )
                            })
                            .child(div().flex_1().min_w_0().px_1().child(crumbs)),
                    )
                    .child(
                        div()
                            .id("fb-btn-hidden")
                            .h(px(28.))
                            .px_2p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if show_hidden { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
                            .border_1()
                            .border_color(if show_hidden { rgb(p.border_strong) } else { rgb(p.secondary_btn_border) })
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(p.secondary_btn_fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.state.folder_browser_include_hidden = !this.state.folder_browser_include_hidden;
                                let cur = this.state.folder_browser_path.clone();
                                this.refresh_host_browser_at(Some(cur), window, cx);
                                cx.notify();
                            }))
                            .child(icons::lucide(if show_hidden { IconName::Eye } else { IconName::EyeOff }, 12., p.text_secondary))
                            .child(i18n::text(lang, "folder.show_hidden")),
                    ),
            )
            .child(Input::new(&self.folder_filter_input))
            .child(dir_list)
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .truncate()
                            .child(effective_target.clone()),
                    )
                    .when(purpose == HostBrowserPurpose::AddProject, |el| {
                        el.child(div().w(px(190.)).child(Input::new(&self.project_alias_input)))
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-add-proj-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-add-proj-submit",
                        submit_label,
                        p,
                        cx.listener(move |this, _, window, cx| {
                            let target = effective_target.trim().to_owned();
                            if target.is_empty() {
                                return;
                            }
                            match purpose_submit {
                                HostBrowserPurpose::AddProject => {
                                    let alias = this.project_alias_input.read(cx).value().trim().to_owned();
                                    if this.state.register_project(&target, if alias.is_empty() { None } else { Some(alias) }).is_ok() {
                                        this.project_alias_input.update(cx, |i, cx| i.set_value("", window, cx));
                                        this.active_overlay = ActiveOverlay::None;
                                    }
                                }
                                HostBrowserPurpose::SkillImportZip | HostBrowserPurpose::SkillImportFolder => {
                                    this.skill_ui.import_source_input.update(cx, |i, cx| i.set_value(target, window, cx));
                                    this.active_overlay = ActiveOverlay::ImportSkillModal;
                                }
                                HostBrowserPurpose::BrowserExtensionPackage | HostBrowserPurpose::BrowserExtensionUnpacked => {
                                    let _ = this.state.install_browser_extension(target);
                                    this.active_overlay = ActiveOverlay::None;
                                }
                                HostBrowserPurpose::BrowserExtensionPackDir => {
                                    let _ = this.state.pack_browser_extension(target);
                                    this.active_overlay = ActiveOverlay::None;
                                }
                                HostBrowserPurpose::BrowserDownloadDir => {
                                    let mut next = this.state.host_workspace_settings.clone();
                                    next.browser_download_dir = Some(target);
                                    let _ = this.state.save_host_workspace_settings(next);
                                    this.active_overlay = ActiveOverlay::None;
                                }
                            }
                            cx.notify();
                        }),
                    )),
            )
    }
}
