//! Composer attach menu, space/project picker, worktree picker, and permission mode picker (`#3`, `#4`, `#23`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::composer_triggers::{ComposerMentionChip, ComposerMentionKind};
use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn overlay_composer_attach_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        self.popover_card(300., p)
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_secondary))
                    .child(i18n::text(lang, "composer.attach_title")),
            )
            .child(self.menu_item_icon(
                "att-local-files",
                IconName::Paperclip,
                i18n::pick(lang, "添加本地文件…（也可直接拖拽）", "Attach local files… (or drag & drop)"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.open_local_file_attachment_picker(window, cx);
                    cx.notify();
                }),
            ))
            .child(self.menu_item(
                "att-diff",
                i18n::text(lang, "composer.attach_diff"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.add_composer_mention(ComposerMentionChip {
                        id: "git:diff".into(),
                        label: "@git:diff".into(),
                        kind: ComposerMentionKind::GitDiff,
                    });
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item(
                "att-browser-page",
                i18n::text(lang, "composer.attach_browser_page"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.add_composer_mention(ComposerMentionChip {
                        id: "browser:page".into(),
                        label: "@browser:page".into(),
                        kind: ComposerMentionKind::BrowserPage,
                    });
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item(
                "att-browser-err",
                i18n::text(lang, "composer.attach_browser_err"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.add_composer_mention(ComposerMentionChip {
                        id: "browser:errors".into(),
                        label: "@browser:errors".into(),
                        kind: ComposerMentionKind::BrowserErrors,
                    });
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
    }

    /// Clean Composer Space/Project Picker (`#3`):
    /// - Under "会话": shows `未分组` and `{group.name}` directly without redundant `会话 ·` prefix
    /// - Under "项目": shows Lucide `Folder` icon + project name ONLY (no emoji, no path clutter).
    pub(in crate::ui) fn overlay_composer_project_picker(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let mut inner = div()
            .id("cp-space-scroll")
            .max_h(px(340.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text_secondary))
                    .child(i18n::text(lang, "nav.session_space")),
            )
            .child(self.menu_item_icon(
                "cp-sp-ung",
                IconName::MessageSquare,
                i18n::text(lang, "nav.ungrouped"),
                p,
                cx.listener(|this, _, window, cx| {
                    match this.state.active_thread.as_ref() {
                        Some(t) if t.summary.space != ThreadSpace::Project && t.summary.worktree_id.is_none() => {
                            let tid = t.summary.id.clone();
                            let _ = this.state.move_thread_to_group(&tid, None);
                        }
                        Some(_) => {
                            this.switch_to_new_draft(ThreadSpace::Session, None, None, window, cx);
                        }
                        None => {
                            this.state.new_thread_draft.space = ThreadSpace::Session;
                            this.state.new_thread_draft.group_id = None;
                            this.state.new_thread_draft.project_id = None;
                            this.state.new_thread_draft.use_worktree = false;
                            this.state.prune_session_disallowed_right_tabs();
                        }
                    }
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ));

        for g in &self.state.session_groups {
            let gid = g.id.clone();
            inner = inner.child(self.menu_item_icon(
                SharedString::from(format!("cp-sp-grp-{gid}")),
                IconName::Folder,
                &g.name,
                p,
                cx.listener(move |this, _, window, cx| {
                    match this.state.active_thread.as_ref() {
                        Some(t) if t.summary.space != ThreadSpace::Project && t.summary.worktree_id.is_none() => {
                            let tid = t.summary.id.clone();
                            let _ = this.state.move_thread_to_group(&tid, Some(gid.clone()));
                        }
                        Some(_) => {
                            this.switch_to_new_draft(ThreadSpace::Session, Some(gid.clone()), None, window, cx);
                        }
                        None => {
                            this.state.new_thread_draft.space = ThreadSpace::Session;
                            this.state.new_thread_draft.group_id = Some(gid.clone());
                            this.state.new_thread_draft.project_id = None;
                            this.state.new_thread_draft.use_worktree = false;
                            this.state.prune_session_disallowed_right_tabs();
                        }
                    }
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ));
        }

        inner = inner.child(
            div()
                .pt_2()
                .px_2()
                .py_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text_secondary))
                .child(i18n::text(lang, "nav.project_space")),
        );
        for pr in &self.state.projects {
            let pid = pr.id.clone();
            let display_name = pr.alias.as_deref().unwrap_or(&pr.name);
            inner = inner.child(self.menu_item_icon(
                SharedString::from(format!("cp-sp-pr-{pid}")),
                IconName::Folder,
                display_name,
                p,
                cx.listener(move |this, _, window, cx| {
                    this.switch_to_new_draft(ThreadSpace::Project, None, Some(pid.clone()), window, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ));
        }

        self.popover_card(280., p).child(inner).child(div().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_icon(
            "cp-sp-add-proj",
            IconName::FolderPlus,
            i18n::text(lang, "nav.add_project"),
            p,
            cx.listener(|this, _, window, cx| {
                this.open_add_project_folder_browser(window, cx);
            }),
        ))
    }

    pub(in crate::ui) fn overlay_composer_worktree_picker(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let use_wt = self.state.new_thread_draft.use_worktree;
        self.popover_card(340., p)
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_secondary))
                    .child(i18n::text(lang, "composer.worktree_title")),
            )
            .child(self.menu_item(
                "wt-local",
                &format!("{}{}", if !use_wt { "✓ " } else { "" }, i18n::text(lang, "composer.wt_local_desc")),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.new_thread_draft.use_worktree = false;
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item(
                "wt-iso",
                &format!("{}{}", if use_wt { "✓ ⌥ " } else { "⌥ " }, i18n::text(lang, "composer.wt_iso_desc")),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.new_thread_draft.use_worktree = true;
                    cx.notify();
                }),
            ))
            .when(use_wt, |el| {
                el.child(
                    div()
                        .px_2()
                        .pt_1()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "composer.wt_branch_label")))
                        .child(Input::new(&self.worktree_branch_input))
                        .child(
                            div().flex().justify_end().child(
                                div()
                                    .id("btn-wt-apply")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(p.primary_btn_bg))
                                    .text_color(rgb(p.primary_btn_fg))
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.new_thread_draft.worktree_branch = this.worktree_branch_input.read(cx).value().trim().to_owned();
                                        this.active_overlay = ActiveOverlay::None;
                                        cx.notify();
                                    }))
                                    .child(i18n::text(lang, "action.done")),
                            ),
                        ),
                )
            })
    }

    /// Unified 4-tier Composer / Side Chat Approval Permission Mode dropdown (`#4`, `#23`).
    pub(in crate::ui) fn overlay_composer_permission_picker(&self, for_side_chat: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let current = if for_side_chat {
            self.state.selected_side_chat_permission()
        } else {
            self.state.selected_composer_permission()
        };
        let options: [(ApprovalPermissionMode, IconName, &str, &str); 4] = match lang {
            Language::ZhCn => [
                (ApprovalPermissionMode::Plan, IconName::Eye, "规划 / 只读", "仅读取与分析，不修改文件也不执行写命令"),
                (ApprovalPermissionMode::Ask, IconName::Shield, "按需审批", "执行命令与编辑操作前按策略请求确认"),
                (
                    ApprovalPermissionMode::AutoEdit,
                    IconName::FilePen,
                    "自动（默认）",
                    "工作区内文件修改自动通过，高危命令仍需确认",
                ),
                (
                    ApprovalPermissionMode::FullAccess,
                    IconName::ShieldAlert,
                    "完全访问",
                    "完全自主执行，不再弹出审批提示（谨慎使用）",
                ),
            ],
            Language::English => [
                (
                    ApprovalPermissionMode::Plan,
                    IconName::Eye,
                    "Plan / Read-only",
                    "Read & analyze only; no file writes or mutating commands",
                ),
                (
                    ApprovalPermissionMode::Ask,
                    IconName::Shield,
                    "Ask on approval",
                    "Prompt for approval before edits or shell commands",
                ),
                (
                    ApprovalPermissionMode::AutoEdit,
                    IconName::FilePen,
                    "Auto (Default)",
                    "Auto-approve workspace edits; still prompt for risky commands",
                ),
                (
                    ApprovalPermissionMode::FullAccess,
                    IconName::ShieldAlert,
                    "Full access",
                    "Run autonomously without approval prompts (use with caution)",
                ),
            ],
        };

        let mut card = self.popover_card(276., p).child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_secondary))
                .child(match lang {
                    Language::ZhCn => "审批与执行权限",
                    Language::English => "Approval & Execution Mode",
                }),
        );
        for (idx, (mode, icon, title, desc)) in options.into_iter().enumerate() {
            let active = current == mode;
            let warn = mode == ApprovalPermissionMode::FullAccess;
            card = card.child(
                div()
                    .id(SharedString::from(format!("perm-opt-{idx}")))
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if for_side_chat {
                            this.state.select_side_chat_permission(mode);
                        } else {
                            this.state.select_composer_permission(mode);
                        }
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .min_w_0()
                            .child(div().pt_0p5().child(icons::lucide(icon, 14., if warn { p.status_warn } else { p.text_secondary })))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if warn { rgb(p.status_warn) } else { rgb(p.text_primary) })
                                            .child(title),
                                    )
                                    .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(desc)),
                            ),
                    )
                    .when(active, |el| el.child(div().pt_0p5().child(icons::lucide(IconName::Check, 13., p.accent_bg)))),
            );
        }
        card
    }
}
