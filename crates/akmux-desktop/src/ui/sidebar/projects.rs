//! Sidebar Project Space list (branch pills, collapsible buckets, 5-thread cap with Show more/less, `#2`, `#4`, `#22`).

use akmux_protocol::{ThreadSpace, ThreadSummary};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::drag::{DraggedProject, SidebarDragGhost};
use super::surface::SidebarSurface;
use crate::i18n::Language;
use crate::state::{ProjectSortMode, SidebarProjection};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_sidebar_projects(&self, proj: &SidebarProjection, active_tid: Option<&str>, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        const MAX_PROJECT_THREADS_PREVIEW: usize = 5;
        let lang = self.state.language;
        let sb = SidebarSurface::resolve(p, self.state.preferences.translucent_sidebar);
        let mut project_section = div().flex().flex_col().gap_0p5();
        match self.state.project_sort {
            ProjectSortMode::ByProject | ProjectSortMode::ByActivity | ProjectSortMode::Manual => {
                for (project, items) in &proj.project_buckets {
                    let pid = project.id.clone();
                    let pid_drag = project.id.clone();
                    let pid_over = project.id.clone();
                    let pid_drop = project.id.clone();
                    let pid_new = project.id.clone();
                    let pid_menu = project.id.clone();
                    let pid_more = project.id.clone();
                    let anchor_key = format!("proj-menu-{}", project.id);
                    let anchor_click = anchor_key.clone();
                    let collapsed = self.state.is_project_collapsed(&pid);
                    let show_all = self.state.expanded_projects_all.contains(&pid);
                    let display = project.alias.as_deref().unwrap_or(&project.name).to_owned();
                    let display_drag = display.clone();
                    let branch = project.current_branch.as_deref().unwrap_or("").trim().to_owned();
                    let has_branch = !branch.is_empty();
                    let dirty = project.is_dirty;
                    project_section = project_section.child(
                        div()
                            .id(SharedString::from(format!("proj-row-{pid_drag}")))
                            .h(px(34.))
                            .px_2()
                            .rounded_lg()
                            .hover(move |s| s.bg(sb.hover_bg))
                            .on_drag(
                                DraggedProject {
                                    project_id: pid_drag,
                                    title: display_drag,
                                },
                                move |dragged, _, _, cx| cx.new(|_| SidebarDragGhost::new(dragged.title.clone(), IconName::Folder, p)),
                            )
                            .drag_over::<DraggedProject>(move |style, dragged, _, _| {
                                if dragged.project_id != pid_over {
                                    style.border_t_2().border_color(rgb(p.accent_bg))
                                } else {
                                    style
                                }
                            })
                            .on_drop(cx.listener(move |this, dragged: &DraggedProject, _, cx| {
                                if dragged.project_id != pid_drop {
                                    this.state.reorder_project_to_target(&dragged.project_id, &pid_drop);
                                    cx.notify();
                                }
                            }))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .id(SharedString::from(format!("proj-hdr-{pid}")))
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.toggle_project_collapsed(&pid);
                                        cx.notify();
                                    }))
                                    .child(lucide(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }, 13., p.text_secondary))
                                    .child(lucide(if collapsed { IconName::Folder } else { IconName::FolderOpen }, 14., p.text_secondary))
                                    .when(project.pinned, |el| el.child(lucide(IconName::Pin, 11., p.text_secondary)))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text_primary))
                                            .truncate()
                                            .child(display),
                                    )
                                    .when(has_branch, |el| {
                                        el.child(
                                            div()
                                                .h(px(20.))
                                                .px_1p5()
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(sb.pill_bg)
                                                .border_1()
                                                .border_color(sb.pill_border)
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(lucide(IconName::GitBranch, 10.5, p.text_secondary))
                                                .child(
                                                    div()
                                                        .max_w(px(76.))
                                                        .truncate()
                                                        .text_size(px(11.))
                                                        .line_height(px(16.))
                                                        .mb(px(1.5))
                                                        .text_color(sb.pill_text)
                                                        .child(branch),
                                                )
                                                .when(dirty, |el2| el2.child(div().w(px(4.)).h(px(4.)).rounded_full().bg(rgb(p.status_warn)))),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("proj-new-{pid_new}")))
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(sb.icon_hover_bg))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.switch_to_new_draft(ThreadSpace::Project, None, Some(pid_new.clone()), window, cx);
                                                this.active_overlay = ActiveOverlay::None;
                                                this.composer_input.update(cx, |i, cx| i.focus(window, cx));
                                                cx.notify();
                                            }))
                                            .child(lucide(IconName::Plus, 13., p.text_secondary)),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("proj-menu-{pid_menu}")))
                                            .relative()
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(sb.icon_hover_bg))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_overlay = ActiveOverlay::ProjectMenu {
                                                    project_id: pid_menu.clone(),
                                                    anchor_key: anchor_click.clone(),
                                                };
                                                cx.notify();
                                            }))
                                            .child(self.anchor_tracker(anchor_key))
                                            .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                                    ),
                            ),
                    );
                    if !collapsed {
                        let visible_items: Vec<&ThreadSummary> = if show_all || items.len() <= MAX_PROJECT_THREADS_PREVIEW {
                            items.iter().collect()
                        } else {
                            let mut vis: Vec<&ThreadSummary> = items.iter().take(MAX_PROJECT_THREADS_PREVIEW).collect();
                            if let Some(aid) = active_tid {
                                if !vis.iter().any(|t| t.id == aid) {
                                    if let Some(active_item) = items.iter().find(|t| t.id == aid) {
                                        vis.push(active_item);
                                    }
                                }
                            }
                            vis
                        };
                        let hidden_count = items.len().saturating_sub(visible_items.len());
                        for t in visible_items {
                            project_section = project_section.child(self.render_thread_row(t, active_tid, 1, p, cx));
                        }
                        if items.len() > MAX_PROJECT_THREADS_PREVIEW {
                            let toggle_label = if show_all {
                                match lang {
                                    Language::ZhCn => "收起".to_owned(),
                                    Language::English => "Show less".to_owned(),
                                }
                            } else {
                                match lang {
                                    Language::ZhCn => format!("显示更多（还有 {hidden_count} 个）"),
                                    Language::English => format!("Show {hidden_count} more"),
                                }
                            };
                            project_section = project_section.child(
                                div()
                                    .id(SharedString::from(format!("proj-more-{pid_more}")))
                                    .h(px(28.))
                                    .pl_6()
                                    .pr_2()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(sb.hover_bg))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(sb.text_secondary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.state.expanded_projects_all.remove(&pid_more) {
                                            this.state.expanded_projects_all.insert(pid_more.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(lucide(if show_all { IconName::ChevronUp } else { IconName::ChevronDown }, 12., p.text_secondary))
                                    .child(toggle_label),
                            );
                        }
                    }
                }
            }
            ProjectSortMode::ByRecent => {
                for t in &proj.recent_project_threads {
                    project_section = project_section.child(self.render_thread_row(t, active_tid, 0, p, cx));
                }
            }
        }
        project_section
    }
}
