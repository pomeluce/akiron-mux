//! Unified Single-Overlay Popover & Modal Stack (`SH-03`, `D3`, `D7`, `D10`).
//!
//! Supports three positioning modes:
//! - `PopoverUp`: upward-anchored directly above a composer button (`Host`, `Space`, `Worktree`, `Attach`, 2-level `Agent × Model`)
//! - `PopoverDown`: downward-anchored directly below a header/sidebar trigger (`ThreadTitleMenu`, sidebar `HostPicker`)
//! - `CenteredModal`: centered dialog with subtle scrim for Search Palette, forms, and confirmations.

mod dispatch;
mod folder_browser;
mod geometry;
mod primitives;
mod settings_dropdown;
mod settings_modals;
mod workspace_popovers;

use gpui_kit::*;

use self::geometry::OverlayPlacement;
use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::overlay_types::BatchThreadActionKind;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_confirm_overlay(&self, p: NeutralPalette, cx: &mut Context<Self>) -> (OverlayPlacement, AnyElement)
    {
        let lang = self.state.language;
        match &self.active_overlay {
            ActiveOverlay::ConfirmDeleteGroup { group_id, group_name } => {
                let gid = group_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定删除分组「{group_name}」？组内会话将自动移至「未分组」，不会删除对话内容。"),
                    Language::English => format!("Delete group \"{group_name}\"? Conversations inside will move to Ungrouped; nothing is deleted."),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.delete_group"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.delete_session_group(&gid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmRemoveProject { project_id, project_name } => {
                let pid = project_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定将「{project_name}」从项目分区移除？磁盘上的代码文件不会被删除。"),
                    Language::English => format!("Remove \"{project_name}\" from Project Space? Disk files will NOT be touched."),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.remove_project"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.remove_project(&pid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmDeleteThread { thread_id, title, delete_native } => {
                let tid = thread_id.clone();
                let del_native = *delete_native;
                let deleted_toast = i18n::text(lang, "toast.thread_deleted");
                let modal_title = if del_native {
                    i18n::text(lang, "modal.delete_thread")
                } else {
                    i18n::text(lang, "modal.hide_thread")
                };
                let body = match (lang, del_native) {
                    (Language::ZhCn, true) => format!("确定永久删除会话「{title}」？此操作将调用原生 Agent CLI 同步删除磁盘上的会话记录，无法恢复。"),
                    (Language::English, true) => {
                        format!("Permanently delete \"{title}\"? This invokes the native Agent CLI to delete the underlying session from disk and cannot be undone.")
                    }
                    (Language::ZhCn, false) => format!("确定从侧栏隐藏会话「{title}」？原生 CLI 磁盘记录会保留，可在设置中随时恢复。"),
                    (Language::English, false) => format!("Hide \"{title}\" from the sidebar? Native CLI history files on disk are preserved."),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        modal_title,
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let res = if del_native {
                                this.state.delete_thread_permanently(&tid)
                            } else {
                                this.state.delete_thread(&tid)
                            };
                            if res.is_ok() && del_native {
                                this.state.push_toast(ToastLevel::Success, deleted_toast);
                            }
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmBatchThreadAction { action, scope_label, thread_ids } => {
                let act = *action;
                let ids = thread_ids.clone();
                let count = ids.len();
                let (title, body, danger) = match (lang, act) {
                    (Language::ZhCn, BatchThreadActionKind::Archive) => (
                        i18n::text(lang, "modal.batch_archive_threads"),
                        format!("确定归档「{scope_label}」下的全部 {count} 个会话？归档后可在「设置 → 已归档的聊天」中查看、恢复或永久删除。"),
                        false,
                    ),
                    (Language::English, BatchThreadActionKind::Archive) => (
                        i18n::text(lang, "modal.batch_archive_threads"),
                        format!("Archive all {count} conversation(s) in \"{scope_label}\"? You can view, restore, or delete them anytime in Settings → Archived Chats."),
                        false,
                    ),
                    (Language::ZhCn, BatchThreadActionKind::Restore) => (
                        i18n::text(lang, "modal.batch_restore_threads"),
                        format!("确定恢复「{scope_label}」中的全部 {count} 个已归档会话？"),
                        false,
                    ),
                    (Language::English, BatchThreadActionKind::Restore) => (
                        i18n::text(lang, "modal.batch_restore_threads"),
                        format!("Restore all {count} archived conversation(s) in \"{scope_label}\"?"),
                        false,
                    ),
                    (Language::ZhCn, BatchThreadActionKind::Delete) => (
                        i18n::text(lang, "modal.batch_delete_threads"),
                        format!("确定永久删除「{scope_label}」下的全部 {count} 个会话？此操作将调用原生 Agent CLI 同步删除磁盘上的会话记录，无法恢复。"),
                        true,
                    ),
                    (Language::English, BatchThreadActionKind::Delete) => (
                        i18n::text(lang, "modal.batch_delete_threads"),
                        format!(
                            "Permanently delete all {count} conversation(s) in \"{scope_label}\"? This invokes the native Agent CLI to delete underlying sessions from disk and cannot be undone."
                        ),
                        true,
                    ),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm_styled(
                        title,
                        &body,
                        danger,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            this.spawn_batch_thread_action(act, ids.clone(), cx);
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmDiscardFile { path } => {
                let path_c = path.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定永久丢弃 `{path}` 的未提交修改？此操作不可撤销。"),
                    Language::English => format!("Permanently discard uncommitted edits to `{path}`?"),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.discard_file"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.discard_diff_file(path_c.clone());
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmUndoTurnEdits { thread_id, turn_id, file_count } => {
                let tid = thread_id.clone();
                let turn = turn_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定撤销本轮对话修改的 {file_count} 个文件？此操作仅恢复本轮开始前的状态，不会覆盖您之前未提交的修改。"),
                    Language::English => {
                        format!("Revert the {file_count} file(s) modified during this turn? Only changes made during this turn are undone; prior uncommitted edits are preserved.")
                    }
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.undo_turn_edits"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.undo_turn_edits(&tid, &turn);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmClearBrowserData => {
                let body = match lang {
                    Language::ZhCn => "确定清除当前内置浏览器的 Cookie、缓存与浏览历史记录？",
                    Language::English => "Clear cookies, cache, and browsing history for the built-in browser?",
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.clear_browser_data"),
                        body,
                        p,
                        cx.listener(|this, _, _, cx| {
                            let _ = this.state.browser_clear_data(true, true, true);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmDeleteSkill { skill_path, skill_name } => {
                let path_c = skill_path.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定删除 Skill「{skill_name}」(`{skill_path}`)？共享此目录的 Agent 都将移除该技能。"),
                    Language::English => format!("Delete skill \"{skill_name}\" at `{skill_path}`? Any Agent sharing this directory will lose access."),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.delete_skill"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.delete_skill(&path_c);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmRevokeDevice { device_id, device_name } => {
                let did = device_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定立即断开并吊销设备「{device_name}」的远程访问权限？"),
                    Language::English => format!("Immediately disconnect and revoke access for \"{device_name}\"?"),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.revoke_device"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.revoke_authorized_device(&did);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmClearBrowserProfile { scope_id } => {
                let sid = scope_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定清空浏览器 Profile「{scope_id}」的 Cookies、localStorage 和缓存？"),
                    Language::English => format!("Delete cookies, localStorage, and cache for profile \"{scope_id}\"?"),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.clear_browser_profile"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.clear_browser_profile(&sid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmDeleteProviderProfile { agent, profile_id, name } => {
                let agent_c = *agent;
                let pid = profile_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定删除 {} 的供应商配置「{name}」及已保存的密钥？", agent_c.display_name()),
                    Language::English => format!("Delete {} provider profile \"{name}\" and its stored credential?", agent_c.display_name()),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.delete_provider"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.delete_provider_profile(agent_c, &pid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmRestoreProviderBackup { agent, backup_id } => {
                let agent_c = *agent;
                let bid = backup_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定从加密备份 `{backup_id}` 恢复 {} 的原生配置文件？", agent_c.display_name()),
                    Language::English => format!("Restore {} native configuration files from backup `{backup_id}`?", agent_c.display_name()),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.restore_backup"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.restore_provider_backup(agent_c, &bid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmRemoveHost { host_id, display_name } => {
                let hid = host_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定断开并移除远程主机「{display_name}」({host_id})？"),
                    Language::English => format!("Disconnect and remove host \"{display_name}\" ({host_id}) from this Desktop client?"),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.remove_host"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.remove_host(&hid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmDeleteScheduledTask { task_id, title } => {
                let tid = task_id.clone();
                let body = match lang {
                    Language::ZhCn => format!("确定永久删除定时任务「{title}」？关联的历史对话记录不会受影响。"),
                    Language::English => format!("Permanently delete scheduled task \"{title}\"? Existing conversation history will not be deleted."),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        i18n::text(lang, "modal.delete_schedule"),
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.delete_scheduled_task(&tid);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            ActiveOverlay::ConfirmRemoveWorktree { worktree_id, branch, is_dirty } => {
                let wid = worktree_id.clone();
                let force = *is_dirty;
                let title = match lang {
                    Language::ZhCn => "删除托管 Worktree",
                    Language::English => "Remove Managed Worktree",
                };
                let body = match (lang, force) {
                    (Language::ZhCn, true) => format!("Worktree 分支「{branch}」包含未提交修改！确认强制删除并丢弃其中所有未提交改动？此操作不可撤销。"),
                    (Language::English, true) => {
                        format!("Worktree branch \"{branch}\" has uncommitted changes! Force-remove it and permanently discard those edits? This cannot be undone.")
                    }
                    (Language::ZhCn, false) => format!("确定删除 Worktree 分支「{branch}」及其工作目录？"),
                    (Language::English, false) => format!("Remove worktree branch \"{branch}\" and its working directory?"),
                };
                (
                    OverlayPlacement::CenteredModal,
                    self.overlay_confirm(
                        title,
                        &body,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.remove_managed_worktree(&wid, force);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            _ => (OverlayPlacement::CenteredModal, div().into_any_element()),
        }
    }
}
