//! Sidebar section menus and New Group popover (`#3`, `#20`).

use akmux_protocol::ThreadSpace;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::{ProjectSortMode, SessionSortMode};
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Anchored popup for creating a new Session Group (`#3`).
    pub(in crate::ui) fn overlay_new_group_popover(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        self.popover_card(268., p)
            .p_3()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "nav.add_group")),
            )
            .child(Input::new(&self.inline_name_input))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_1p5()
                    .child(self.secondary_btn(
                        "btn-new-grp-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-new-grp-ok",
                        i18n::text(lang, "action.create"),
                        p,
                        cx.listener(|this, _, window, cx| {
                            let name = this.inline_name_input.read(cx).value().trim().to_owned();
                            if !name.is_empty() {
                                let _ = this.state.create_session_group(&name);
                                this.inline_name_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.active_overlay = ActiveOverlay::None;
                                cx.notify();
                            }
                        }),
                    )),
            )
    }

    /// Anchored `⋯` menu on the sidebar "会话" header (`#3`, `#5`, `#20`).
    pub(in crate::ui) fn overlay_session_section_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let sort = self.state.session_sort;
        let all_collapsed = !self.state.session_groups.is_empty() && self.state.session_groups.iter().all(|g| g.collapsed);
        let session_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Session && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();

        let card = self
            .popover_card(240., p)
            .child(self.menu_item_icon(
                "ssm-new-grp",
                IconName::FolderPlus,
                i18n::text(lang, "nav.add_group"),
                p,
                cx.listener(|this, _, window, cx| {
                    let ph = i18n::text(this.state.language, "nav.group_name_placeholder");
                    this.inline_name_input.update(cx, |i, cx| {
                        i.set_placeholder(ph, window, cx);
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.active_overlay = ActiveOverlay::NewGroupPopover {
                        anchor_key: "sidebar-session-more".into(),
                    };
                    cx.notify();
                }),
            ))
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "ssm-sort-recent",
                if sort == SessionSortMode::Recent { IconName::Check } else { IconName::Clock },
                match lang {
                    Language::ZhCn => "默认（最近更新）",
                    Language::English => "Default (Recent)",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_session_sort(SessionSortMode::Recent);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ssm-sort-created",
                if sort == SessionSortMode::Created { IconName::Check } else { IconName::Calendar },
                match lang {
                    Language::ZhCn => "按时间升序（旧→新）",
                    Language::English => "Sort by Time (Oldest)",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_session_sort(SessionSortMode::Created);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ssm-sort-name",
                if sort == SessionSortMode::Name { IconName::Check } else { IconName::ArrowDownAZ },
                i18n::text(lang, "nav.sort_by_name"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_session_sort(SessionSortMode::Name);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ssm-sort-manual",
                if sort == SessionSortMode::Manual { IconName::Check } else { IconName::ArrowUpDown },
                match lang {
                    Language::ZhCn => "手动排序",
                    Language::English => "Manual Order",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_session_sort(SessionSortMode::Manual);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when(!self.state.session_groups.is_empty(), |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_icon(
                    "ssm-toggle-collapse",
                    if all_collapsed { IconName::ChevronsUpDown } else { IconName::ChevronsDownUp },
                    if all_collapsed {
                        i18n::text(lang, "nav.expand_all")
                    } else {
                        i18n::text(lang, "nav.collapse_all")
                    },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let target = !all_collapsed;
                        let ids: Vec<String> = this.state.session_groups.iter().map(|g| g.id.clone()).collect();
                        for gid in ids {
                            let _ = this.state.toggle_group_collapsed(&gid, target);
                        }
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            });
        self.append_batch_thread_menu_items(
            card,
            "ssm",
            "menu.archive_session_threads",
            "menu.delete_session_threads",
            i18n::text(lang, "nav.session_space").to_owned(),
            session_ids,
            true,
            p,
            cx,
        )
    }

    /// Anchored `⋯` menu on the sidebar "项目" header (`#5`, `#20`).
    pub(in crate::ui) fn overlay_project_section_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let sort = self.state.project_sort;
        let all_collapsed = !self.state.projects.is_empty() && self.state.projects.iter().all(|pr| self.state.is_project_collapsed(&pr.id));
        let project_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Project && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();

        let card = self
            .popover_card(240., p)
            .child(self.menu_item_icon(
                "psm-by-proj",
                if sort == ProjectSortMode::ByProject { IconName::Check } else { IconName::ArrowDownAZ },
                match lang {
                    Language::ZhCn => "默认（按项目名称）",
                    Language::English => "Default (By Name)",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_project_sort(ProjectSortMode::ByProject);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "psm-by-activity",
                if sort == ProjectSortMode::ByActivity { IconName::Check } else { IconName::Clock },
                match lang {
                    Language::ZhCn => "按项目活跃时间",
                    Language::English => "Sort Projects by Activity",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_project_sort(ProjectSortMode::ByActivity);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "psm-by-recent",
                if sort == ProjectSortMode::ByRecent { IconName::Check } else { IconName::Clock },
                match lang {
                    Language::ZhCn => "按时间平铺会话",
                    Language::English => "Flat Recent Threads",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_project_sort(ProjectSortMode::ByRecent);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "psm-by-manual",
                if sort == ProjectSortMode::Manual { IconName::Check } else { IconName::ArrowUpDown },
                match lang {
                    Language::ZhCn => "手动排序",
                    Language::English => "Manual Order",
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.set_project_sort(ProjectSortMode::Manual);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when(!self.state.projects.is_empty(), |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_icon(
                    "psm-toggle-collapse",
                    if all_collapsed { IconName::ChevronsUpDown } else { IconName::ChevronsDownUp },
                    if all_collapsed {
                        i18n::text(lang, "nav.expand_all")
                    } else {
                        i18n::text(lang, "nav.collapse_all")
                    },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.state.set_all_projects_collapsed(!all_collapsed);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            });
        self.append_batch_thread_menu_items(
            card,
            "psm",
            "menu.archive_all_project_threads",
            "menu.delete_all_project_threads",
            i18n::text(lang, "nav.project_space").to_owned(),
            project_ids,
            true,
            p,
            cx,
        )
    }
}
