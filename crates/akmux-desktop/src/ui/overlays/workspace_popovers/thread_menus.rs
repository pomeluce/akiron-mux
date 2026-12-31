//! Sidebar Thread context menu and top ThreadTitleMenu dropdown (`D10`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp, InlineRenameTarget};

impl AkironMuxApp
{
    fn append_thread_group_and_tail_items(
        &self,
        mut card: Stateful<Div>,
        id_prefix: &'static str,
        thread_id: &str,
        title: String,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div>
    {
        let lang = self.state.language;
        let is_session_space = self.state.threads.iter().find(|t| t.id == thread_id).is_some_and(|t| t.space == ThreadSpace::Session);
        // Project threads belong strictly to their Project folder — never expose "Move to group" (`#16`).
        if is_session_space && !self.state.session_groups.is_empty() {
            let t_ung = thread_id.to_owned();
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
                    SharedString::from(format!("{id_prefix}-mv-none")),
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
                let tid_g = thread_id.to_owned();
                card = card.child(self.menu_item(
                    SharedString::from(format!("{id_prefix}-mv-{gid}")),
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

        // Manual reorder controls (`#5`)
        let tid_up = thread_id.to_owned();
        let tid_down = thread_id.to_owned();
        card = card
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                SharedString::from(format!("{id_prefix}-move-up")),
                IconName::ArrowUp,
                match lang {
                    crate::i18n::Language::ZhCn => "上移",
                    crate::i18n::Language::English => "Move Up",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.state.move_session_manual_order(&tid_up, true);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                SharedString::from(format!("{id_prefix}-move-down")),
                IconName::ArrowDown,
                match lang {
                    crate::i18n::Language::ZhCn => "下移",
                    crate::i18n::Language::English => "Move Down",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.state.move_session_manual_order(&tid_down, false);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ));

        let t_arch = thread_id.to_owned();
        let t_del = thread_id.to_owned();
        card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                SharedString::from(format!("{id_prefix}-archive")),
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
                SharedString::from(format!("{id_prefix}-delete")),
                IconName::Trash,
                i18n::text(lang, "menu.delete_thread"),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmDeleteThread {
                        thread_id: t_del.clone(),
                        title: title.clone(),
                        delete_native: true,
                    };
                    cx.notify();
                }),
            ))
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
        let t_prom = thread_id.clone();

        let card = self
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
        self.append_thread_group_and_tail_items(card, "tm", &thread_id, title, p, cx)
    }

    /// ChatGPT-style top active thread tab dropdown (`D10`).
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

        let card = self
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
        self.append_thread_group_and_tail_items(card, "ttm", &tid, title, p, cx)
    }
}
