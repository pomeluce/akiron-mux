//! Individual sidebar thread row with inline rename, semantic status tags (`#4`), and anchored context menu.

use akmux_protocol::{AttentionState, PendingInteractionKind, ThreadSpace, ThreadSummary, TurnStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::drag::{DraggedThread, SidebarDragGhost};
use super::surface::SidebarSurface;
use crate::i18n;
use crate::state::ShellMode;
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::{ActiveOverlay, AkironMuxApp, InlineRenameTarget};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SidebarThreadStatus
{
    WaitingApproval,
    WaitingQuestion,
    Running,
    Completed,
    Failed,
}

/// Resolves the highest-priority sidebar status tag for a thread summary (`#4`).
/// Dynamic interaction/execution states (`WaitingApproval`, `WaitingQuestion`, `Running`) remain
/// persistently visible even when focused; static terminal states (`Completed`, `Failed`) only
/// show when the thread is NOT currently focused.
pub(crate) fn resolve_sidebar_thread_status(t: &ThreadSummary, is_focused: bool) -> Option<SidebarThreadStatus>
{
    match t.pending_interaction {
        Some(PendingInteractionKind::Approval) => return Some(SidebarThreadStatus::WaitingApproval),
        Some(PendingInteractionKind::Question) => return Some(SidebarThreadStatus::WaitingQuestion),
        None => {}
    }
    if t.attention == AttentionState::Interaction || t.active_turn_status == Some(TurnStatus::WaitingApproval) {
        return Some(SidebarThreadStatus::WaitingApproval);
    }
    if matches!(t.active_turn_status, Some(TurnStatus::Running | TurnStatus::Queued)) {
        return Some(SidebarThreadStatus::Running);
    }
    if is_focused {
        return None;
    }
    if t.attention == AttentionState::Completion {
        return Some(SidebarThreadStatus::Completed);
    }
    if t.active_turn_status == Some(TurnStatus::Failed) {
        return Some(SidebarThreadStatus::Failed);
    }
    None
}

fn render_status_tag(status: SidebarThreadStatus, lang: i18n::Language, p: NeutralPalette) -> Div
{
    let (label_key, accent_hex, show_dot) = match status {
        SidebarThreadStatus::WaitingApproval => ("nav.status_waiting_approval", p.status_warn, false),
        SidebarThreadStatus::WaitingQuestion => ("nav.status_waiting_question", p.accent_bg, false),
        SidebarThreadStatus::Running => ("nav.status_running", p.text_secondary, true),
        SidebarThreadStatus::Completed => ("nav.status_completed", p.status_ok, false),
        SidebarThreadStatus::Failed => ("nav.status_failed", p.status_error, false),
    };
    let bg_alpha = if p.is_dark { 0x24 } else { 0x16 };
    let border_alpha = if p.is_dark { 0x48 } else { 0x38 };
    let bg_color = rgba((accent_hex << 8) | bg_alpha);
    let border_color = rgba((accent_hex << 8) | border_alpha);
    let text_color = if status == SidebarThreadStatus::Running {
        rgb(p.text_secondary)
    } else {
        rgb(accent_hex)
    };

    div()
        .h(px(19.))
        .px_1p5()
        .rounded_full()
        .flex_shrink_0()
        .bg(bg_color)
        .border_1()
        .border_color(border_color)
        .flex()
        .items_center()
        .gap_1()
        .when(show_dot, |el| el.child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(p.accent_bg))))
        .child(
            div()
                .text_size(px(10.5))
                .line_height(px(15.))
                .mb(px(1.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_color)
                .child(i18n::text(lang, label_key)),
        )
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_thread_row(&self, t: &ThreadSummary, active_id: Option<&str>, depth: u8, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let sb = SidebarSurface::resolve(p, self.state.preferences.translucent_sidebar);
        let selected = active_id == Some(t.id.as_str()) && self.state.shell_mode == ShellMode::Workspace;
        let renaming = self.inline_rename_target.as_ref() == Some(&InlineRenameTarget::SidebarThread(t.id.clone()));
        let tid = t.id.clone();
        let tid_menu = t.id.clone();
        let anchor_key = format!("thr-menu-{}", t.id);
        let anchor_click = anchor_key.clone();
        let status_tag = resolve_sidebar_thread_status(t, selected);
        let left_pad = if depth > 0 { px(24.) } else { px(12.) };

        if renaming {
            return div()
                .h(px(34.))
                .pl(left_pad)
                .pr_2()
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
                        .id(SharedString::from(format!("thr-ren-ok-{}", t.id)))
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(move |s| s.bg(sb.icon_hover_bg))
                        .on_click(cx.listener(|this, _, window, cx| this.commit_inline_rename(window, cx)))
                        .child(lucide(IconName::Check, 13., p.text_primary)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("thr-ren-cancel-{}", t.id)))
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(move |s| s.bg(sb.icon_hover_bg))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_inline_rename(cx)))
                        .child(lucide(IconName::X, 13., p.text_secondary)),
                )
                .into_any_element();
        }

        let target_id_over = t.id.clone();
        let target_id_drop = t.id.clone();
        let target_space = t.space;
        let target_project_over = t.project_id.clone();
        let target_project_drop = t.project_id.clone();
        let target_group_drop = t.group_id.clone();
        let can_drag = matches!(t.space, ThreadSpace::Session | ThreadSpace::Project);

        let mut row = div()
            .id(SharedString::from(format!("thr-item-{}", t.id)))
            .h(px(32.))
            .pl(left_pad)
            .pr_2()
            .rounded_lg()
            .border_1()
            .border_color(if selected { sb.active_border } else { rgba(0x00000000) })
            .bg(if selected { sb.active_bg } else { rgba(0x00000000) })
            .hover(move |s| s.bg(if selected { sb.active_bg } else { sb.hover_bg }))
            .flex()
            .items_center()
            .justify_between()
            .gap_1();

        if can_drag {
            let drag_payload = DraggedThread {
                thread_id: t.id.clone(),
                space: t.space,
                project_id: t.project_id.clone(),
                title: t.title.clone(),
            };
            row = row
                .on_drag(drag_payload, move |dragged, _, _, cx| {
                    cx.new(|_| SidebarDragGhost::new(dragged.title.clone(), IconName::MessageSquare, p))
                })
                .drag_over::<DraggedThread>(move |style, dragged, _, _| {
                    let compatible =
                        dragged.thread_id != target_id_over && dragged.space == target_space && (target_space != ThreadSpace::Project || dragged.project_id == target_project_over);
                    if compatible {
                        style.border_t_2().border_color(rgb(p.accent_bg))
                    } else {
                        style
                    }
                })
                .on_drop(cx.listener(move |this, dragged: &DraggedThread, _, cx| {
                    let compatible =
                        dragged.thread_id != target_id_drop && dragged.space == target_space && (target_space != ThreadSpace::Project || dragged.project_id == target_project_drop);
                    if compatible {
                        if target_space == ThreadSpace::Session {
                            let cur_grp = this.state.threads.iter().find(|x| x.id == dragged.thread_id).and_then(|x| x.group_id.clone());
                            if cur_grp != target_group_drop {
                                let _ = this.state.move_thread_to_group(&dragged.thread_id, target_group_drop.clone());
                            }
                        }
                        this.state.reorder_session_to_target(&dragged.thread_id, &target_id_drop);
                        cx.notify();
                    }
                }));
        }

        row.child(
            div()
                .id(SharedString::from(format!("thr-row-{}", t.id)))
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.switch_to_thread(&tid, window, cx);
                    cx.notify();
                }))
                .child(agent_icon(t.agent, 14., p))
                .when(t.worktree_id.is_some(), |el| el.child(lucide(IconName::GitBranch, 11., p.text_secondary)))
                .when(t.scheduled_task_count > 0, |el| el.child(lucide(IconName::Clock, 11., p.text_secondary)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .font_weight(if selected { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                        .text_color(if selected { rgb(p.text_primary) } else { sb.text_secondary })
                        .truncate()
                        .child(t.title.clone()),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .when_some(status_tag, |el, st| el.child(render_status_tag(st, lang, p)))
                .child(
                    div()
                        .id(SharedString::from(format!("thr-menu-{}", t.id)))
                        .relative()
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(move |s| s.bg(sb.icon_hover_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::ThreadMenu {
                                thread_id: tid_menu.clone(),
                                anchor_key: anchor_click.clone(),
                            };
                            cx.notify();
                        }))
                        .child(self.anchor_tracker(anchor_key))
                        .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::{AgentKind, AttentionState, PendingInteractionKind, ThreadSpace, ThreadSummary, TurnStatus};

    use super::{resolve_sidebar_thread_status, SidebarThreadStatus};

    fn mk_summary() -> ThreadSummary
    {
        ThreadSummary {
            id: "t-1".into(),
            host_id: "local".into(),
            agent: AgentKind::Codex,
            native_session_id: None,
            title: "Test".into(),
            cwd: "/tmp".into(),
            space: ThreadSpace::Session,
            group_id: None,
            project_id: None,
            worktree_id: None,
            pinned: false,
            archived: false,
            read_only_history: false,
            is_live: true,
            active_turn_status: None,
            attention: AttentionState::None,
            pending_interaction: None,
            scheduled_task_count: 0,
            next_schedule_run_at: None,
            additions: 0,
            deletions: 0,
            updated_at: "2026-12-28T00:00:00Z".into(),
        }
    }

    #[test]
    fn resolves_approval_question_running_completed_and_failed_sidebar_tags()
    {
        let mut s = mk_summary();
        assert_eq!(resolve_sidebar_thread_status(&s, false), None);
        assert_eq!(resolve_sidebar_thread_status(&s, true), None);

        s.active_turn_status = Some(TurnStatus::Running);
        assert_eq!(resolve_sidebar_thread_status(&s, false), Some(SidebarThreadStatus::Running));
        assert_eq!(resolve_sidebar_thread_status(&s, true), Some(SidebarThreadStatus::Running));

        s.pending_interaction = Some(PendingInteractionKind::Approval);
        s.attention = AttentionState::Interaction;
        s.active_turn_status = Some(TurnStatus::WaitingApproval);
        assert_eq!(resolve_sidebar_thread_status(&s, false), Some(SidebarThreadStatus::WaitingApproval));
        assert_eq!(resolve_sidebar_thread_status(&s, true), Some(SidebarThreadStatus::WaitingApproval));

        s.pending_interaction = Some(PendingInteractionKind::Question);
        assert_eq!(resolve_sidebar_thread_status(&s, false), Some(SidebarThreadStatus::WaitingQuestion));
        assert_eq!(resolve_sidebar_thread_status(&s, true), Some(SidebarThreadStatus::WaitingQuestion));

        // Static terminal tags (`Completed`, `Failed`) show ONLY when unfocused, never when focused.
        s.pending_interaction = None;
        s.attention = AttentionState::Completion;
        s.active_turn_status = Some(TurnStatus::Completed);
        assert_eq!(resolve_sidebar_thread_status(&s, false), Some(SidebarThreadStatus::Completed));
        assert_eq!(resolve_sidebar_thread_status(&s, true), None);

        s.attention = AttentionState::None;
        s.active_turn_status = Some(TurnStatus::Failed);
        assert_eq!(resolve_sidebar_thread_status(&s, false), Some(SidebarThreadStatus::Failed));
        assert_eq!(resolve_sidebar_thread_status(&s, true), None);
    }
}
