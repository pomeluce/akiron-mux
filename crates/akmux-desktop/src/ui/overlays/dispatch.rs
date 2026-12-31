//! Active overlay routing and dispatch (`SH-03`, `D3`, `D7`, `D10`).

use gpui_kit::*;

use super::geometry::OverlayPlacement;
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_active_overlay(&self, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let (placement, card): (OverlayPlacement, AnyElement) = match &self.active_overlay {
            ActiveOverlay::None => return div().into_any_element(),
            ActiveOverlay::NewGroupPopover { anchor_key } => (
                OverlayPlacement::PopoverDown {
                    anchor: anchor_key.clone(),
                    width: 268.,
                    estimated_height: 112.,
                },
                self.overlay_new_group_popover(p, cx).into_any_element(),
            ),
            ActiveOverlay::SessionSectionMenu { anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 240.,
                    estimated_height: 340.,
                },
                self.overlay_session_section_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::ProjectSectionMenu { anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 240.,
                    estimated_height: 320.,
                },
                self.overlay_project_section_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::DiscoveredSectionMenu { anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 248.,
                    estimated_height: 160.,
                },
                self.overlay_discovered_section_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::DiscoveredGroupMenu { cwd, folder_name, anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 248.,
                    estimated_height: 200.,
                },
                self.overlay_discovered_group_menu(cwd.clone(), folder_name.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::DiffScopeMenu { anchor_key } => (
                OverlayPlacement::PopoverDown {
                    anchor: anchor_key.clone(),
                    width: if self.diff_scope_commits_submenu_open { 496. } else { 228. },
                    estimated_height: 320.,
                },
                self.overlay_diff_scope_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::FileTreeContextMenu { rel_path, is_dir, anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 224.,
                    estimated_height: 196.,
                },
                self.overlay_file_tree_context_menu(rel_path.clone(), *is_dir, p, cx).into_any_element(),
            ),
            ActiveOverlay::RightTabMenu { tab_id, anchor_key } => (
                OverlayPlacement::PopoverDown {
                    anchor: anchor_key.clone(),
                    width: 214.,
                    estimated_height: 180.,
                },
                self.overlay_right_tab_menu(tab_id.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::SettingsDropdown { key, anchor_key, searchable } => (
                OverlayPlacement::PopoverDown {
                    anchor: anchor_key.clone(),
                    width: if *searchable { 280. } else { 236. },
                    estimated_height: if *searchable { 340. } else { 260. },
                },
                self.overlay_settings_dropdown(key.clone(), *searchable, p, cx).into_any_element(),
            ),
            ActiveOverlay::OfficialQuotaPopover { anchor_key } => (
                OverlayPlacement::PopoverUp {
                    anchor: anchor_key.clone(),
                    width: 328.,
                    estimated_height: 300.,
                },
                self.overlay_official_quota_popover(p, cx).into_any_element(),
            ),
            ActiveOverlay::HostPicker { anchor } => {
                let est_h = (self.state.hosts.len() as f32 * 38. + 92.).clamp(120., 360.);
                let placement = if *anchor == "composer-host" {
                    OverlayPlacement::PopoverUp {
                        anchor: (*anchor).to_owned(),
                        width: 260.,
                        estimated_height: est_h,
                    }
                } else {
                    OverlayPlacement::PopoverDown {
                        anchor: (*anchor).to_owned(),
                        width: 260.,
                        estimated_height: est_h,
                    }
                };
                (placement, self.overlay_host_picker(p, cx).into_any_element())
            }
            ActiveOverlay::ComposerAttachMenu => (
                OverlayPlacement::PopoverUp {
                    anchor: "composer-attach".into(),
                    width: 216.,
                    estimated_height: 176.,
                },
                self.overlay_composer_attach_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::ComposerProjectPicker => (
                OverlayPlacement::PopoverUp {
                    anchor: "composer-space".into(),
                    width: 360.,
                    estimated_height: 360.,
                },
                self.overlay_composer_project_picker(p, cx).into_any_element(),
            ),
            ActiveOverlay::ComposerWorktreePicker => (
                OverlayPlacement::PopoverUp {
                    anchor: "composer-worktree".into(),
                    width: 340.,
                    estimated_height: 280.,
                },
                self.overlay_composer_worktree_picker(p, cx).into_any_element(),
            ),
            ActiveOverlay::ComposerAgentModelPicker => (
                OverlayPlacement::PopoverUp {
                    anchor: "composer-agent-model".into(),
                    width: 636.,
                    estimated_height: 400.,
                },
                self.overlay_composer_agent_model_picker(false, p, cx).into_any_element(),
            ),
            ActiveOverlay::ComposerPermissionPicker => (
                OverlayPlacement::PopoverUp {
                    anchor: "composer-permission".into(),
                    width: 276.,
                    estimated_height: 240.,
                },
                self.overlay_composer_permission_picker(false, p, cx).into_any_element(),
            ),
            ActiveOverlay::SideChatAgentModelPicker => (
                OverlayPlacement::PopoverUp {
                    anchor: "side-chat-agent-model".into(),
                    width: 636.,
                    estimated_height: 400.,
                },
                self.overlay_composer_agent_model_picker(true, p, cx).into_any_element(),
            ),
            ActiveOverlay::SideChatPermissionPicker => (
                OverlayPlacement::PopoverUp {
                    anchor: "side-chat-permission".into(),
                    width: 276.,
                    estimated_height: 240.,
                },
                self.overlay_composer_permission_picker(true, p, cx).into_any_element(),
            ),
            ActiveOverlay::ThreadTitleMenu => {
                let is_session = self.state.active_thread.as_ref().is_some_and(|t| t.summary.space == akmux_protocol::ThreadSpace::Session);
                let grp_extra = if is_session && !self.state.session_groups.is_empty() {
                    64. + self.state.session_groups.len() as f32 * 34.
                } else {
                    0.
                };
                (
                    OverlayPlacement::PopoverDown {
                        anchor: "thread-title-menu".into(),
                        width: 268.,
                        estimated_height: (390. + grp_extra).min(640.),
                    },
                    self.overlay_thread_title_menu(p, cx).into_any_element(),
                )
            }
            ActiveOverlay::SearchPalette => (OverlayPlacement::CenteredModal, self.overlay_search_palette(p, cx).into_any_element()),
            ActiveOverlay::MermaidLightbox { code, kind_label } => (
                OverlayPlacement::CenteredModal,
                self.overlay_mermaid_lightbox(code.clone(), kind_label.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::AddProjectModal => (OverlayPlacement::CenteredModal, self.overlay_add_project(p, cx).into_any_element()),
            ActiveOverlay::EditProjectAliasModal { project_id } => (
                OverlayPlacement::CenteredModal,
                self.overlay_edit_project_alias(project_id.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::EditProjectHookModal { project_id } => (
                OverlayPlacement::CenteredModal,
                self.overlay_edit_project_hook(project_id.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::GroupMenu { group_id, anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 248.,
                    estimated_height: 240.,
                },
                self.overlay_group_menu(group_id.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::ProjectMenu { project_id, anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 260.,
                    estimated_height: 360.,
                },
                self.overlay_project_menu(project_id.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::ThreadMenu { thread_id, anchor_key } => {
                let is_session = self
                    .state
                    .threads
                    .iter()
                    .find(|t| t.id == *thread_id)
                    .is_some_and(|t| t.space == akmux_protocol::ThreadSpace::Session);
                let grp_extra = if is_session && !self.state.session_groups.is_empty() {
                    64. + self.state.session_groups.len() as f32 * 34.
                } else {
                    0.
                };
                (
                    OverlayPlacement::PopoverContext {
                        anchor: anchor_key.clone(),
                        width: 248.,
                        estimated_height: (272. + grp_extra).min(600.),
                    },
                    self.overlay_thread_menu(thread_id.clone(), p, cx).into_any_element(),
                )
            }
            ActiveOverlay::ThreadScheduleModal => (OverlayPlacement::CenteredModal, self.overlay_thread_schedule_modal(p, cx).into_any_element()),
            ActiveOverlay::BrowserExtensionsMenu => (
                OverlayPlacement::PopoverDown {
                    anchor: "browser-extensions".into(),
                    width: 276.,
                    estimated_height: 280.,
                },
                self.overlay_browser_extensions_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::BrowserMoreMenu => (
                OverlayPlacement::PopoverDown {
                    anchor: "browser-more".into(),
                    width: 268.,
                    estimated_height: 280.,
                },
                self.overlay_browser_more_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::PluginsAddMenu { anchor_key } => (
                OverlayPlacement::PopoverDown {
                    anchor: anchor_key.clone(),
                    width: 226.,
                    estimated_height: 180.,
                },
                self.overlay_plugins_add_menu(p, cx).into_any_element(),
            ),
            ActiveOverlay::AddMarketplaceModal { kind } => (OverlayPlacement::CenteredModal, self.overlay_add_marketplace_modal(*kind, p, cx).into_any_element()),
            ActiveOverlay::MarketplaceInstallMenu { item, anchor_key } => (
                OverlayPlacement::PopoverContext {
                    anchor: anchor_key.clone(),
                    width: 264.,
                    estimated_height: 240.,
                },
                self.overlay_marketplace_install_menu((**item).clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::AddMcpServerModal => (OverlayPlacement::CenteredModal, self.overlay_add_mcp_modal(p, cx).into_any_element()),
            ActiveOverlay::SkillDetailModal {
                skill_path,
                skill_name,
                description,
                scope,
                read_only,
                markdown,
            } => (
                OverlayPlacement::CenteredModal,
                self.overlay_skill_detail_modal(skill_path.clone(), skill_name.clone(), description.clone(), *scope, *read_only, markdown.clone(), p, cx)
                    .into_any_element(),
            ),
            ActiveOverlay::PluginDetailModal { plugin_id } => (
                OverlayPlacement::CenteredModal,
                self.overlay_plugin_detail_modal(plugin_id.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::McpDetailModal { agent, name } => (
                OverlayPlacement::CenteredModal,
                self.overlay_mcp_detail_modal(*agent, name.clone(), p, cx).into_any_element(),
            ),
            ActiveOverlay::NewSkillModal => (OverlayPlacement::CenteredModal, self.overlay_new_skill_modal(p, cx).into_any_element()),
            ActiveOverlay::ImportSkillModal => (OverlayPlacement::CenteredModal, self.overlay_import_skill_modal(p, cx).into_any_element()),
            ActiveOverlay::SkillEditorModal {
                skill_path,
                skill_name,
                read_only,
            } => (
                OverlayPlacement::CenteredModal,
                self.overlay_skill_editor_modal(skill_path.clone(), skill_name.clone(), *read_only, p, cx)
                    .into_any_element(),
            ),
            ActiveOverlay::ConfirmDeleteGroup { .. }
            | ActiveOverlay::ConfirmRemoveProject { .. }
            | ActiveOverlay::ConfirmDeleteThread { .. }
            | ActiveOverlay::ConfirmBatchThreadAction { .. }
            | ActiveOverlay::ConfirmDiscardFile { .. }
            | ActiveOverlay::ConfirmUndoTurnEdits { .. }
            | ActiveOverlay::ConfirmClearBrowserData
            | ActiveOverlay::ConfirmDeleteSkill { .. }
            | ActiveOverlay::ConfirmRevokeDevice { .. }
            | ActiveOverlay::ConfirmClearBrowserProfile { .. }
            | ActiveOverlay::ConfirmDeleteProviderProfile { .. }
            | ActiveOverlay::ConfirmRestoreProviderBackup { .. }
            | ActiveOverlay::ConfirmRemoveHost { .. }
            | ActiveOverlay::ConfirmDeleteScheduledTask { .. }
            | ActiveOverlay::ConfirmRemoveWorktree { .. } => self.render_confirm_overlay(p, cx),
        };

        self.render_overlay_positioned(placement, card, cx)
    }
}
