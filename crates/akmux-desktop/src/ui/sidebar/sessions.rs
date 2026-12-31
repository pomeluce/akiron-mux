//! Sidebar Session Space list (pinned, ungrouped, and collapsible groups with inline rename, `#1`, `#2`).

use akmux_protocol::ThreadSpace;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use super::drag::{DraggedGroup, DraggedThread, SidebarDragGhost};
use super::surface::SidebarSurface;
use crate::i18n;
use crate::state::SidebarProjection;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp, InlineRenameTarget};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_sidebar_sessions(&self, proj: &SidebarProjection, active_tid: Option<&str>, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let sb = SidebarSurface::resolve(p, self.state.preferences.translucent_sidebar);
        let mut session_section = div().flex().flex_col().gap_0p5();
        if !proj.pinned_sessions.is_empty() {
            session_section = session_section.child(
                div()
                    .px_2()
                    .pt_1()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(sb.text_secondary)
                    .child(i18n::text(lang, "nav.pinned")),
            );
            for t in &proj.pinned_sessions {
                session_section = session_section.child(self.render_thread_row(t, active_tid, 0, p, cx));
            }
        }
        for t in &proj.ungrouped_sessions {
            session_section = session_section.child(self.render_thread_row(t, active_tid, 0, p, cx));
        }
        for (group, items) in &proj.grouped_sessions {
            let gid = group.id.clone();
            let gid_drag = group.id.clone();
            let gid_over = group.id.clone();
            let gid_drop = group.id.clone();
            let gid_drop_thr = group.id.clone();
            let gid_new = group.id.clone();
            let gid_menu = group.id.clone();
            let anchor_key = format!("grp-menu-{}", group.id);
            let anchor_click = anchor_key.clone();
            let collapsed = group.collapsed;
            let renaming_this_group = self.inline_rename_target.as_ref() == Some(&InlineRenameTarget::SidebarGroup(group.id.clone()));

            let group_row: AnyElement = if renaming_this_group {
                div()
                    .h(px(34.))
                    .px_2()
                    .rounded_lg()
                    .bg(sb.active_bg)
                    .border_1()
                    .border_color(sb.active_border)
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.inline_name_input)))
                    .child(
                        div()
                            .id(SharedString::from(format!("grp-ren-ok-{gid}")))
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(sb.icon_hover_bg))
                            .on_click(cx.listener(|this, _, window, cx| this.commit_inline_rename(window, cx)))
                            .child(lucide(IconName::Check, 13., p.text_primary)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("grp-ren-cancel-{gid}")))
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(sb.icon_hover_bg))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_inline_rename(cx)))
                            .child(lucide(IconName::X, 13., p.text_secondary)),
                    )
                    .into_any_element()
            } else {
                div()
                    .id(SharedString::from(format!("grp-row-{gid_drag}")))
                    .h(px(34.))
                    .px_2()
                    .rounded_lg()
                    .hover(move |s| s.bg(sb.hover_bg))
                    .on_drag(
                        DraggedGroup {
                            group_id: gid_drag,
                            title: group.name.clone(),
                        },
                        move |dragged, _, _, cx| cx.new(|_| SidebarDragGhost::new(dragged.title.clone(), IconName::Folder, p)),
                    )
                    .drag_over::<DraggedGroup>(move |style, dragged, _, _| {
                        if dragged.group_id != gid_over {
                            style.border_t_2().border_color(rgb(p.accent_bg))
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, dragged: &DraggedGroup, _, cx| {
                        if dragged.group_id != gid_drop {
                            let _ = this.state.reorder_session_group_to_target(&dragged.group_id, &gid_drop);
                            cx.notify();
                        }
                    }))
                    .drag_over::<DraggedThread>(move |style, dragged, _, _| {
                        if dragged.space == ThreadSpace::Session {
                            style.bg(sb.active_bg).border_1().border_color(rgb(p.accent_bg))
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, dragged: &DraggedThread, _, cx| {
                        if dragged.space == ThreadSpace::Session {
                            let _ = this.state.move_thread_to_group(&dragged.thread_id, Some(gid_drop_thr.clone()));
                            cx.notify();
                        }
                    }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("grp-hdr-{gid}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.state.toggle_group_collapsed(&gid, !collapsed);
                                cx.notify();
                            }))
                            .child(lucide(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }, 13., p.text_secondary))
                            .child(lucide(if collapsed { IconName::Folder } else { IconName::FolderOpen }, 14., p.text_secondary))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .truncate()
                                    .child(group.name.clone()),
                            )
                            .child(div().text_size(px(11.)).text_color(sb.text_secondary).child(format!("{}", items.len()))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                div()
                                    .id(SharedString::from(format!("grp-new-{gid_new}")))
                                    .p_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(sb.icon_hover_bg))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_to_new_draft(ThreadSpace::Session, Some(gid_new.clone()), None, window, cx);
                                        this.active_overlay = ActiveOverlay::None;
                                        this.composer_input.update(cx, |i, cx| i.focus(window, cx));
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::Plus, 13., p.text_secondary)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("grp-menu-{gid_menu}")))
                                    .relative()
                                    .p_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(sb.icon_hover_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_overlay = ActiveOverlay::GroupMenu {
                                            group_id: gid_menu.clone(),
                                            anchor_key: anchor_click.clone(),
                                        };
                                        cx.notify();
                                    }))
                                    .child(self.anchor_tracker(anchor_key))
                                    .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                            ),
                    )
                    .into_any_element()
            };
            session_section = session_section.child(group_row);
            if !collapsed {
                for t in items {
                    session_section = session_section.child(self.render_thread_row(t, active_tid, 1, p, cx));
                }
            }
        }
        session_section
    }
}
