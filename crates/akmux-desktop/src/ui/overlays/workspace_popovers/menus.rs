//! Sidebar Group / Project / Thread context menus and top ThreadTitleMenu dropdown (`D10`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::overlay_types::BatchThreadActionKind;
use crate::ui::{ActiveOverlay, AkironMuxApp, InlineRenameTarget};

impl AkironMuxApp
{
    pub(in crate::ui) fn overlay_group_menu(&self, group_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let group = self.state.session_groups.iter().find(|g| g.id == group_id);
        let gname = group.map(|g| g.name.clone()).unwrap_or_default();
        let group_thread_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Session && t.group_id.as_deref() == Some(group_id.as_str()) && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let count = group_thread_ids.len();
        let gid1 = group_id.clone();
        let gname1 = gname.clone();
        let gid2 = group_id;
        let gname2 = gname.clone();
        let arch_ids = group_thread_ids.clone();
        let arch_scope = gname.clone();
        let del_ids = group_thread_ids;
        let del_scope = gname;

        self.popover_card(248., p)
            .child(self.menu_item_icon(
                "gm-rename",
                IconName::Pencil,
                i18n::text(lang, "menu.rename_group"),
                p,
                cx.listener(move |this, _, window, cx| {
                    this.start_inline_rename(InlineRenameTarget::SidebarGroup(gid1.clone()), gname1.clone(), window, cx);
                }),
            ))
            .when(count > 0, |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
                    .child(self.menu_item_icon(
                        "gm-archive-all",
                        IconName::Archive,
                        &format!("{} ({count})", i18n::text(lang, "menu.archive_folder_threads")),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                                action: BatchThreadActionKind::Archive,
                                scope_label: arch_scope.clone(),
                                thread_ids: arch_ids.clone(),
                            };
                            cx.notify();
                        }),
                    ))
                    .child(self.menu_item_danger_icon(
                        "gm-delete-all",
                        IconName::Trash,
                        &format!("{} ({count})", i18n::text(lang, "menu.delete_folder_threads")),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                                action: BatchThreadActionKind::Delete,
                                scope_label: del_scope.clone(),
                                thread_ids: del_ids.clone(),
                            };
                            cx.notify();
                        }),
                    ))
            })
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_danger_icon(
                "gm-delete",
                IconName::Trash,
                i18n::text(lang, "menu.delete_group"),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmDeleteGroup {
                        group_id: gid2.clone(),
                        group_name: gname2.clone(),
                    };
                    cx.notify();
                }),
            ))
    }

    pub(in crate::ui) fn overlay_project_menu(&self, project_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let proj = self.state.projects.iter().find(|pr| pr.id == project_id).cloned();
        let pname = proj.as_ref().map(|pr| pr.alias.clone().unwrap_or_else(|| pr.name.clone())).unwrap_or_default();
        let is_pinned = proj.as_ref().is_some_and(|pr| pr.pinned);
        let project_thread_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Project && t.project_id.as_deref() == Some(project_id.as_str()) && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let count = project_thread_ids.len();
        let p1 = project_id.clone();
        let p2 = project_id.clone();
        let p3_alias = project_id.clone();
        let p3_hook = project_id.clone();
        let p4 = project_id;
        let pname4 = pname.clone();
        let arch_ids = project_thread_ids.clone();
        let arch_scope = pname.clone();
        let del_ids = project_thread_ids;
        let del_scope = pname;
        let proj_for_alias = proj.clone();
        let proj_for_hook = proj;

        self.popover_card(260., p)
            .child(self.menu_item_icon(
                "pm-pin",
                if is_pinned { IconName::PinOff } else { IconName::Pin },
                if is_pinned {
                    i18n::text(lang, "menu.unpin_project")
                } else {
                    i18n::text(lang, "menu.pin_project")
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.state.update_project(&p1, None, Some(!is_pinned), None);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "pm-wt",
                IconName::GitBranch,
                i18n::text(lang, "menu.new_wt_thread"),
                p,
                cx.listener(move |this, _, window, cx| {
                    this.switch_to_new_draft(ThreadSpace::Project, None, Some(p2.clone()), window, cx);
                    this.state.new_thread_draft.use_worktree = true;
                    this.active_overlay = ActiveOverlay::None;
                    this.composer_input.update(cx, |i, cx| i.focus(window, cx));
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "pm-edit-alias",
                IconName::Pencil,
                i18n::text(lang, "menu.edit_project_alias"),
                p,
                cx.listener(move |this, _, window, cx| {
                    if let Some(pr) = &proj_for_alias {
                        this.project_alias_input.update(cx, |i, cx| {
                            i.set_value(pr.alias.clone().unwrap_or_default(), window, cx);
                            i.focus(window, cx);
                        });
                    }
                    this.active_overlay = ActiveOverlay::EditProjectAliasModal { project_id: p3_alias.clone() };
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "pm-edit-hook",
                IconName::Terminal,
                i18n::text(lang, "menu.edit_project_hook"),
                p,
                cx.listener(move |this, _, window, cx| {
                    if let Some(pr) = &proj_for_hook {
                        this.project_hook_input.update(cx, |i, cx| {
                            i.set_value(pr.setup_hook.clone().unwrap_or_default(), window, cx);
                            i.focus(window, cx);
                        });
                    }
                    this.active_overlay = ActiveOverlay::EditProjectHookModal { project_id: p3_hook.clone() };
                    cx.notify();
                }),
            ))
            .when(count > 0, |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
                    .child(self.menu_item_icon(
                        "pm-archive-all",
                        IconName::Archive,
                        &format!("{} ({count})", i18n::text(lang, "menu.archive_project_threads")),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                                action: BatchThreadActionKind::Archive,
                                scope_label: arch_scope.clone(),
                                thread_ids: arch_ids.clone(),
                            };
                            cx.notify();
                        }),
                    ))
                    .child(self.menu_item_danger_icon(
                        "pm-delete-all",
                        IconName::Trash,
                        &format!("{} ({count})", i18n::text(lang, "menu.delete_project_threads")),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                                action: BatchThreadActionKind::Delete,
                                scope_label: del_scope.clone(),
                                thread_ids: del_ids.clone(),
                            };
                            cx.notify();
                        }),
                    ))
            })
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_danger_icon(
                "pm-rm",
                IconName::Trash,
                i18n::text(lang, "menu.remove_project"),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmRemoveProject {
                        project_id: p4.clone(),
                        project_name: pname4.clone(),
                    };
                    cx.notify();
                }),
            ))
    }

    /// Context menu on the sidebar "已发现历史" header (`DiscoveredSectionMenu`).
    pub(in crate::ui) fn overlay_discovered_section_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let discovered_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Discovered && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let count = discovered_ids.len();
        let scope = i18n::text(lang, "nav.discovered_inbox").to_owned();
        let arch_ids = discovered_ids.clone();
        let arch_scope = scope.clone();
        let del_ids = discovered_ids;
        let del_scope = scope;

        self.popover_card(248., p).when(count > 0, |el| {
            el.child(self.menu_item_icon(
                "dsm-archive-all",
                IconName::Archive,
                &format!("{} ({count})", i18n::text(lang, "menu.archive_discovered_threads")),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                        action: BatchThreadActionKind::Archive,
                        scope_label: arch_scope.clone(),
                        thread_ids: arch_ids.clone(),
                    };
                    cx.notify();
                }),
            ))
            .child(self.menu_item_danger_icon(
                "dsm-delete-all",
                IconName::Trash,
                &format!("{} ({count})", i18n::text(lang, "menu.delete_discovered_threads")),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                        action: BatchThreadActionKind::Delete,
                        scope_label: del_scope.clone(),
                        thread_ids: del_ids.clone(),
                    };
                    cx.notify();
                }),
            ))
        })
    }

    /// Context menu on an individual Discovered folder row (`DiscoveredGroupMenu`).
    pub(in crate::ui) fn overlay_discovered_group_menu(&self, cwd: String, folder_name: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let cwd_trimmed = cwd.trim().to_owned();
        let can_promote = !cwd_trimmed.is_empty();
        let group_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Discovered && t.cwd.trim() == cwd_trimmed && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let count = group_ids.len();
        let promote_cwd = cwd;
        let arch_ids = group_ids.clone();
        let arch_scope = folder_name.clone();
        let del_ids = group_ids;
        let del_scope = folder_name;

        self.popover_card(248., p)
            .when(can_promote, |el| {
                el.child(self.menu_item_icon(
                    "dgm-promote",
                    IconName::FolderPlus,
                    i18n::text(lang, "nav.promote_project"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.register_project(&promote_cwd, None);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .when(can_promote && count > 0, |el| el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))))
            .when(count > 0, |el| {
                el.child(self.menu_item_icon(
                    "dgm-archive-all",
                    IconName::Archive,
                    &format!("{} ({count})", i18n::text(lang, "menu.archive_folder_threads")),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                            action: BatchThreadActionKind::Archive,
                            scope_label: arch_scope.clone(),
                            thread_ids: arch_ids.clone(),
                        };
                        cx.notify();
                    }),
                ))
                .child(self.menu_item_danger_icon(
                    "dgm-delete-all",
                    IconName::Trash,
                    &format!("{} ({count})", i18n::text(lang, "menu.delete_folder_threads")),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                            action: BatchThreadActionKind::Delete,
                            scope_label: del_scope.clone(),
                            thread_ids: del_ids.clone(),
                        };
                        cx.notify();
                    }),
                ))
            })
    }

    pub(in crate::ui) fn overlay_thread_menu(&self, thread_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let thread = self.state.threads.iter().find(|t| t.id == thread_id).cloned();
        let title = thread.as_ref().map(|t| t.title.clone()).unwrap_or_default();
        let pinned = thread.as_ref().is_some_and(|t| t.pinned);
        let is_discovered = thread.as_ref().is_some_and(|t| t.space == ThreadSpace::Discovered);

        let t_pin = thread_id.clone();
        let t_ren = thread_id.clone();
        let title_ren = title.clone();
        let t_ung = thread_id.clone();
        let t_arch = thread_id.clone();
        let t_del = thread_id.clone();
        let title_del = title;
        let t_prom = thread_id.clone();

        let mut box_el = self
            .popover_card(248., p)
            .child(self.menu_item_icon(
                "tm-pin",
                if pinned { IconName::PinOff } else { IconName::Pin },
                if pinned { i18n::text(lang, "menu.unpin") } else { i18n::text(lang, "menu.pin") },
                p,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.state.update_thread_meta(&t_pin, None, Some(!pinned), None);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "tm-ren",
                IconName::Pencil,
                i18n::text(lang, "menu.rename"),
                p,
                cx.listener(move |this, _, window, cx| {
                    this.start_inline_rename(InlineRenameTarget::SidebarThread(t_ren.clone()), title_ren.clone(), window, cx);
                }),
            ))
            .when(is_discovered, |el| {
                el.child(self.menu_item_icon(
                    "tm-promote",
                    IconName::FolderOpen,
                    i18n::text(lang, "menu.promote_project"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.promote_discovered_to_project(&t_prom, None);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            });

        if !self.state.session_groups.is_empty() {
            box_el = box_el
                .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
                .child(
                    div()
                        .px_2()
                        .py_0p5()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(i18n::text(lang, "menu.move_to_group")),
                )
                .child(self.menu_item(
                    "tm-mv-none",
                    i18n::text(lang, "nav.ungrouped"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.move_thread_to_group(&t_ung, None);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ));
            for g in &self.state.session_groups {
                let gid = g.id.clone();
                let tid_g = thread_id.clone();
                box_el = box_el.child(self.menu_item(
                    SharedString::from(format!("tm-mv-{gid}")),
                    &g.name,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.move_thread_to_group(&tid_g, Some(gid.clone()));
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ));
            }
        }

        box_el
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "tm-arch",
                IconName::Archive,
                i18n::text(lang, "menu.archive"),
                p,
                cx.listener(move |this, _, _, cx| {
                    if this.state.update_thread_meta(&t_arch, None, None, Some(true)).is_ok() {
                        let msg = i18n::text(this.state.language, "toast.thread_archived").to_owned();
                        this.state.push_toast(ToastLevel::Success, msg);
                    }
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_danger_icon(
                "tm-del",
                IconName::Trash,
                i18n::text(lang, "menu.delete_thread"),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmDeleteThread {
                        thread_id: t_del.clone(),
                        title: title_del.clone(),
                        delete_native: true,
                    };
                    cx.notify();
                }),
            ))
    }

    /// ChatGPT-style top active thread tab dropdown (`D10`, Item 7 real Delete).
    pub(in crate::ui) fn overlay_thread_title_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let Some(active) = self.state.active_thread.as_ref() else {
            return self.popover_card(268., p);
        };
        let tid = active.summary.id.clone();
        let title = active.summary.title.clone();
        let pinned = active.summary.pinned;
        let is_discovered = active.summary.space == ThreadSpace::Discovered;
        let resume_cmd = self.state.active_thread_resume_command();
        let copied_msg = i18n::text(lang, "toast.copied");

        let t_pin = tid.clone();
        let t_ren = tid.clone();
        let title_ren = title.clone();
        let t_prom = tid.clone();
        let t_ung = tid.clone();
        let t_arch = tid.clone();
        let t_del = tid.clone();
        let title_del = title;

        let mut card = self
            .popover_card(268., p)
            .child(self.menu_item_icon(
                "ttm-pin",
                if pinned { IconName::PinOff } else { IconName::Pin },
                if pinned { i18n::text(lang, "menu.unpin") } else { i18n::text(lang, "menu.pin") },
                p,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.state.update_thread_meta(&t_pin, None, Some(!pinned), None);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ttm-rename",
                IconName::Pencil,
                i18n::text(lang, "menu.rename"),
                p,
                cx.listener(move |this, _, window, cx| {
                    this.start_inline_rename(InlineRenameTarget::TopThreadTitle(t_ren.clone()), title_ren.clone(), window, cx);
                }),
            ))
            .child(self.menu_item_icon(
                "ttm-copy-md",
                IconName::Copy,
                i18n::text(lang, "menu.copy_markdown"),
                p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(md) = this.state.export_active_thread_markdown() {
                        this.copy_to_clipboard(md, copied_msg, cx);
                    }
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when_some(resume_cmd, |el, cmd| {
                el.child(self.menu_item_icon(
                    "ttm-copy-resume",
                    IconName::Terminal,
                    i18n::text(lang, "menu.copy_resume"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.copy_to_clipboard(cmd.clone(), copied_msg, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(self.menu_item_icon(
                "ttm-fork",
                IconName::GitFork,
                i18n::text(lang, "menu.fork_thread"),
                p,
                cx.listener(|this, _, _, cx| {
                    let _ = this.state.fork_active_thread();
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ttm-schedule",
                IconName::Clock,
                i18n::text(lang, "menu.attach_schedule"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.open_thread_schedule_modal(window, cx);
                }),
            ))
            .when(is_discovered, |el| {
                el.child(self.menu_item_icon(
                    "ttm-promote",
                    IconName::FolderOpen,
                    i18n::text(lang, "menu.promote_project"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.promote_discovered_to_project(&t_prom, None);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            });

        if !self.state.session_groups.is_empty() {
            card = card
                .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
                .child(
                    div()
                        .px_2()
                        .py_0p5()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(i18n::text(lang, "menu.move_to_group")),
                )
                .child(self.menu_item(
                    "ttm-mv-none",
                    i18n::text(lang, "nav.ungrouped"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.move_thread_to_group(&t_ung, None);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ));
            for g in &self.state.session_groups {
                let gid = g.id.clone();
                let tid_g = tid.clone();
                card = card.child(self.menu_item(
                    SharedString::from(format!("ttm-mv-{gid}")),
                    &g.name,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.move_thread_to_group(&tid_g, Some(gid.clone()));
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ));
            }
        }

        card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "ttm-archive",
                IconName::Archive,
                i18n::text(lang, "menu.archive"),
                p,
                cx.listener(move |this, _, _, cx| {
                    if this.state.update_thread_meta(&t_arch, None, None, Some(true)).is_ok() {
                        let msg = i18n::text(this.state.language, "toast.thread_archived").to_owned();
                        this.state.push_toast(ToastLevel::Success, msg);
                    }
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_danger_icon(
                "ttm-delete",
                IconName::Trash,
                i18n::text(lang, "menu.delete_thread"),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmDeleteThread {
                        thread_id: t_del.clone(),
                        title: title_del.clone(),
                        delete_native: true,
                    };
                    cx.notify();
                }),
            ))
    }
}
