//! Sidebar Group / Project / Discovered container context menus (`D10`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::overlay_types::BatchThreadActionKind;
use crate::ui::{ActiveOverlay, AkironMuxApp, InlineRenameTarget};

impl AkironMuxApp
{
    /// Appends the shared "Archive all (N)" / "Delete all (N)" batch confirmation entries to any
    /// sidebar container context menu when `thread_ids` is non-empty.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui::overlays) fn append_batch_thread_menu_items(
        &self,
        mut card: Stateful<Div>,
        id_prefix: &'static str,
        archive_key: &'static str,
        delete_key: &'static str,
        scope_label: String,
        thread_ids: Vec<String>,
        leading_divider: bool,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div>
    {
        let count = thread_ids.len();
        if count == 0 {
            return card;
        }
        let lang = self.state.language;
        let arch_ids = thread_ids.clone();
        let arch_scope = scope_label.clone();
        let del_ids = thread_ids;
        let del_scope = scope_label;

        if leading_divider {
            card = card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)));
        }
        card.child(self.menu_item_icon(
            SharedString::from(format!("{id_prefix}-archive-all")),
            IconName::Archive,
            &format!("{} ({count})", i18n::text(lang, archive_key)),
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
            SharedString::from(format!("{id_prefix}-delete-all")),
            IconName::Trash,
            &format!("{} ({count})", i18n::text(lang, delete_key)),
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
    }

    pub(in crate::ui) fn overlay_group_menu(&self, group_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let gname = self.state.session_groups.iter().find(|g| g.id == group_id).map(|g| g.name.clone()).unwrap_or_default();
        let group_thread_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Session && t.group_id.as_deref() == Some(group_id.as_str()) && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let gid1 = group_id.clone();
        let gname1 = gname.clone();
        let gid2 = group_id;
        let gname2 = gname.clone();

        let card = self.popover_card(248., p).child(self.menu_item_icon(
            "gm-rename",
            IconName::Pencil,
            i18n::text(lang, "menu.rename_group"),
            p,
            cx.listener(move |this, _, window, cx| {
                this.start_inline_rename(InlineRenameTarget::SidebarGroup(gid1.clone()), gname1.clone(), window, cx);
            }),
        ));
        let card = self.append_batch_thread_menu_items(
            card,
            "gm",
            "menu.archive_folder_threads",
            "menu.delete_folder_threads",
            gname,
            group_thread_ids,
            true,
            p,
            cx,
        );
        card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_danger_icon(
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
        let p1 = project_id.clone();
        let p2 = project_id.clone();
        let p3_alias = project_id.clone();
        let p3_hook = project_id.clone();
        let p_up = project_id.clone();
        let p_down = project_id.clone();
        let p4 = project_id;
        let pname4 = pname.clone();
        let proj_for_alias = proj.clone();
        let proj_for_hook = proj;

        let card = self
            .popover_card(260., p)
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
                "pm-move-up",
                IconName::ArrowUp,
                match lang {
                    crate::i18n::Language::ZhCn => "上移项目",
                    crate::i18n::Language::English => "Move Project Up",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.state.move_project_manual_order(&p_up, true);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "pm-move-down",
                IconName::ArrowDown,
                match lang {
                    crate::i18n::Language::ZhCn => "下移项目",
                    crate::i18n::Language::English => "Move Project Down",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.state.move_project_manual_order(&p_down, false);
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
            ));
        let card = self.append_batch_thread_menu_items(
            card,
            "pm",
            "menu.archive_project_threads",
            "menu.delete_project_threads",
            pname,
            project_thread_ids,
            true,
            p,
            cx,
        );
        card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_danger_icon(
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
        self.append_batch_thread_menu_items(
            self.popover_card(248., p),
            "dsm",
            "menu.archive_discovered_threads",
            "menu.delete_discovered_threads",
            i18n::text(lang, "nav.discovered_inbox").to_owned(),
            discovered_ids,
            false,
            p,
            cx,
        )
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
        let promote_cwd = cwd;

        let card = self.popover_card(248., p).when(can_promote, |el| {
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
        });
        self.append_batch_thread_menu_items(
            card,
            "dgm",
            "menu.archive_folder_threads",
            "menu.delete_folder_threads",
            folder_name,
            group_ids,
            can_promote,
            p,
            cx,
        )
    }
}
