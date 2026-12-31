//! Right Sidebar → Files right-pane search bar and expandable IDE File Tree (`#6`, `#18`).

use akmux_protocol::{WorkspaceDirEntry, WorkspaceFileGitStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

fn git_status_badge(status: WorkspaceFileGitStatus, p: NeutralPalette) -> Option<(&'static str, u32)>
{
    match status {
        WorkspaceFileGitStatus::None => None,
        WorkspaceFileGitStatus::Modified => Some(("M", p.status_warn)),
        WorkspaceFileGitStatus::Added => Some(("A", p.status_ok)),
        WorkspaceFileGitStatus::Untracked => Some(("U", p.status_ok)),
        WorkspaceFileGitStatus::Deleted => Some(("D", p.status_error)),
        WorkspaceFileGitStatus::Renamed => Some(("R", p.status_warn)),
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_files_tree_pane(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let cwd = self.state.active_cwd().unwrap_or_default();
        let search_q = self.files_search_input.read(cx).value().trim().to_owned();
        let tree_rows: Vec<(usize, WorkspaceDirEntry)> = if search_q.is_empty() {
            self.state.flattened_workspace_tree()
        } else {
            self.state.workspace_search_hits.iter().cloned().map(|e| (0usize, e)).collect()
        };
        let selected_rel = self.state.workspace_file_preview.as_ref().map(|pr| pr.rel_path.as_str());
        let tree_width = self.state.files_tree_width_px.clamp(150.0, 460.0);

        let root_name = std::path::Path::new(&cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&cwd)
            .to_owned();

        let has_expanded_dirs = !self.state.workspace_expanded_dirs.is_empty();
        let show_hidden = self.state.workspace_include_hidden;
        let tree_toolbar = div()
            .p_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_1p5()
            .child(Input::new(&self.files_search_input))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_secondary))
                            .truncate()
                            .child(root_name),
                    )
                    // Uniform 24×24px Lucide icon buttons (`#6`: Expand/Collapse toggle, Eye/EyeOff hidden files, Refresh)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id("btn-files-collapse-all")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if has_expanded_dirs {
                                            this.state.workspace_expanded_dirs.clear();
                                        } else {
                                            let top_dirs: Vec<String> = this.state.workspace_dir_entries.iter().filter(|e| e.is_dir).map(|e| e.rel_path.clone()).collect();
                                            for d in top_dirs {
                                                let _ = this.state.toggle_workspace_dir_expand(&d);
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(lucide(
                                        if has_expanded_dirs { IconName::ChevronsDownUp } else { IconName::ChevronsUpDown },
                                        13.,
                                        p.text_secondary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("btn-files-toggle-hidden")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if show_hidden { rgb(p.border_strong) } else { rgb(p.border) })
                                    .bg(if show_hidden { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.workspace_include_hidden = !this.state.workspace_include_hidden;
                                        let _ = this.state.refresh_workspace_dir(None);
                                        cx.notify();
                                    }))
                                    .child(lucide(
                                        if show_hidden { IconName::Eye } else { IconName::EyeOff },
                                        13.,
                                        if show_hidden { p.text_primary } else { p.text_secondary },
                                    )),
                            )
                            .child(
                                div()
                                    .id("btn-files-refresh")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let _ = this.state.refresh_workspace_dir(None);
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::RotateCw, 13., p.text_secondary)),
                            ),
                    ),
            );

        let mut tree_list = div()
            .id("files-tree-scroll")
            .track_scroll(&self.files_tree_scroll_handle)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_1p5()
            .pr_3()
            .flex()
            .flex_col()
            .gap_0p5();
        if tree_rows.is_empty() {
            tree_list = tree_list.child(div().p_3().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "inspector.files_ready")));
        } else {
            for (idx, (depth, entry)) in tree_rows.iter().enumerate() {
                let rel = entry.rel_path.clone();
                let rel_ctx = entry.rel_path.clone();
                let is_dir = entry.is_dir;
                let anchor_key = format!("ftree-ctx-{idx}");
                let anchor_click = anchor_key.clone();
                let is_expanded = is_dir && self.state.workspace_expanded_dirs.contains(&rel);
                let is_selected = !is_dir && selected_rel == Some(rel.as_str());
                let badge = git_status_badge(entry.git_status, p);
                let label = if search_q.is_empty() { &entry.name } else { &entry.rel_path };
                let indent_px = (*depth as f32) * 14.0 + 6.0;

                tree_list = tree_list.child(
                    div()
                        .id(SharedString::from(format!("file-row-{idx}")))
                        .relative()
                        .pl(px(indent_px))
                        .pr_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(if is_selected { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, _, cx| {
                                this.active_overlay = ActiveOverlay::FileTreeContextMenu {
                                    rel_path: rel_ctx.clone(),
                                    is_dir,
                                    anchor_key: anchor_click.clone(),
                                };
                                cx.notify();
                            }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if is_dir {
                                let _ = this.state.toggle_workspace_dir_expand(&rel);
                                cx.notify();
                            } else {
                                this.open_workspace_file_smart(rel.clone(), cx);
                            }
                        }))
                        .child(self.anchor_tracker(anchor_key))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(if is_dir {
                                    lucide(if is_expanded { IconName::ChevronDown } else { IconName::ChevronRight }, 11., p.text_secondary).into_any_element()
                                } else {
                                    div().w(px(11.)).into_any_element()
                                })
                                .child(lucide(
                                    if is_dir {
                                        if is_expanded {
                                            IconName::FolderOpen
                                        } else {
                                            IconName::Folder
                                        }
                                    } else {
                                        IconName::FileText
                                    },
                                    13.,
                                    if is_selected { p.accent_bg } else { p.text_secondary },
                                ))
                                .child(div().text_xs().text_color(rgb(p.text_primary)).truncate().child(label.clone())),
                        )
                        .when_some(badge, |el, (ch, col)| {
                            el.child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(col)).child(ch))
                        }),
                );
            }
        }

        let tree_scrollbar = self.render_vertical_scrollbar("files-tree", &self.files_tree_scroll_handle, p, cx);
        div()
            .w(px(tree_width))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(p.sidebar_bg))
            .flex()
            .flex_col()
            .child(tree_toolbar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(tree_list)
                    .when_some(tree_scrollbar, |el, sb| el.child(sb)),
            )
    }
}
