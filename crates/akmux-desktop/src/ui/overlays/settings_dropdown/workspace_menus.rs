//! Sidebar section menus, New Group popover, and File Tree context menu (`#3`, `#13`, `#20`).

use akmux_protocol::{HostKind, ThreadSpace};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::{ProjectSortMode, SessionSortMode};
use crate::theme::NeutralPalette;
use crate::ui::overlay_types::BatchThreadActionKind;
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

    /// Anchored `⋯` menu on the sidebar "会话" header (`#3`, `#20`).
    pub(in crate::ui) fn overlay_session_section_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let by_recent = self.state.session_sort == SessionSortMode::Recent;
        let all_collapsed = !self.state.session_groups.is_empty() && self.state.session_groups.iter().all(|g| g.collapsed);
        let session_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Session && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let session_count = session_ids.len();
        let scope = i18n::text(lang, "nav.session_space").to_owned();
        let arch_ids = session_ids.clone();
        let arch_scope = scope.clone();
        let del_ids = session_ids;
        let del_scope = scope;

        self.popover_card(240., p)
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
                if by_recent { IconName::Check } else { IconName::Clock },
                i18n::text(lang, "nav.sort_by_recent"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.session_sort = SessionSortMode::Recent;
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ssm-sort-name",
                if !by_recent { IconName::Check } else { IconName::ArrowDownAZ },
                i18n::text(lang, "nav.sort_by_name"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.session_sort = SessionSortMode::Name;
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
            })
            .when(session_count > 0, |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
                    .child(self.menu_item_icon(
                        "ssm-archive-all",
                        IconName::Archive,
                        &format!("{} ({session_count})", i18n::text(lang, "menu.archive_session_threads")),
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
                        "ssm-delete-all",
                        IconName::Trash,
                        &format!("{} ({session_count})", i18n::text(lang, "menu.delete_session_threads")),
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

    /// Anchored `⋯` menu on the sidebar "项目" header (`#20`).
    pub(in crate::ui) fn overlay_project_section_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let by_proj = self.state.project_sort == ProjectSortMode::ByProject;
        let all_collapsed = !self.state.projects.is_empty() && self.state.projects.iter().all(|pr| self.state.is_project_collapsed(&pr.id));
        let project_ids: Vec<String> = self
            .state
            .threads
            .iter()
            .filter(|t| !t.archived && t.space == ThreadSpace::Project && self.state.enabled_agents.contains(&t.agent))
            .map(|t| t.id.clone())
            .collect();
        let project_count = project_ids.len();
        let scope = i18n::text(lang, "nav.project_space").to_owned();
        let arch_ids = project_ids.clone();
        let arch_scope = scope.clone();
        let del_ids = project_ids;
        let del_scope = scope;

        self.popover_card(240., p)
            .child(self.menu_item_icon(
                "psm-by-proj",
                if by_proj { IconName::Check } else { IconName::Folder },
                i18n::text(lang, "nav.sort_by_project"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.project_sort = ProjectSortMode::ByProject;
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "psm-by-recent",
                if !by_proj { IconName::Check } else { IconName::Clock },
                i18n::text(lang, "nav.sort_by_recent"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.project_sort = ProjectSortMode::ByRecent;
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
            })
            .when(project_count > 0, |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
                    .child(self.menu_item_icon(
                        "psm-archive-all",
                        IconName::Archive,
                        &format!("{} ({project_count})", i18n::text(lang, "menu.archive_all_project_threads")),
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
                        "psm-delete-all",
                        IconName::Trash,
                        &format!("{} ({project_count})", i18n::text(lang, "menu.delete_all_project_threads")),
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

    /// Right-click context menu for Right Sidebar File Tree items (`#13`):
    /// Reveal in system file manager (Local host), Copy Full Path, Copy Relative Path, Cite in Chat.
    pub(in crate::ui) fn overlay_file_tree_context_menu(&self, rel_path: String, is_dir: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let cwd = self.state.active_cwd().unwrap_or_default();
        let full_path = join_host_path(&cwd, &rel_path);
        let is_local_host = self.state.active_host_info().is_some_and(|h| h.kind == HostKind::Local);

        let full_reveal = full_path.clone();
        let full_copy = full_path.clone();
        let rel_copy = rel_path.clone();
        let rel_cite = rel_path.clone();

        self.popover_card(224., p)
            .when(is_local_host, |el| {
                el.child(self.menu_item_icon(
                    "ftx-reveal",
                    IconName::FolderOpen,
                    match lang {
                        Language::ZhCn => "在文件管理器中打开",
                        Language::English => "Reveal in File Manager",
                    },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        reveal_in_system_file_manager(&full_reveal, is_dir);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(self.menu_item_icon(
                "ftx-copy-full",
                IconName::Copy,
                match lang {
                    Language::ZhCn => "复制完整路径",
                    Language::English => "Copy Full Path",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.copy_to_clipboard(full_copy.clone(), copied_msg, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ftx-copy-rel",
                IconName::FileText,
                match lang {
                    Language::ZhCn => "复制相对路径",
                    Language::English => "Copy Relative Path",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.copy_to_clipboard(rel_copy.clone(), copied_msg, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when(!is_dir, |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_icon(
                    "ftx-cite",
                    IconName::AtSign,
                    i18n::text(lang, "inspector.cite_in_chat"),
                    p,
                    cx.listener(move |this, _, window, cx| {
                        let token = format!("@{rel_cite} ");
                        let cur = this.composer_input.read(cx).value().to_string();
                        if !cur.contains(token.trim()) {
                            let insert_text = if cur.is_empty() || cur.ends_with(char::is_whitespace) {
                                token
                            } else {
                                format!(" {token}")
                            };
                            this.composer_input.update(cx, |ta, cx| {
                                ta.insert(&insert_text, window, cx);
                                ta.focus(window, cx);
                            });
                        }
                        this.state.cite_file_in_composer(&rel_cite);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
    }

    /// Context menu for Right Sidebar tabs (right-click any tab or click top-bar `⋯`, `#6`).
    pub(in crate::ui) fn overlay_right_tab_menu(&self, tab_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let total = self.state.right_tabs.len();
        let tab_idx = self.state.right_tabs.iter().position(|t| t.id == tab_id);
        let has_others = total > 1;
        let has_right = tab_idx.is_some_and(|i| i + 1 < total);
        let browser_url = self.state.right_tabs.iter().find(|t| t.id == tab_id).and_then(|t| match &t.kind {
            crate::state::RightTabKind::Browser { url, .. } if !url.trim().is_empty() && url != "about:blank" => Some(url.clone()),
            _ => None,
        });

        let tid_close = tab_id.clone();
        let tid_others = tab_id.clone();
        let tid_right = tab_id;

        self.popover_card(214., p)
            .child(self.menu_item_icon(
                "rtm-new",
                IconName::Plus,
                i18n::pick(lang, "新建标签页", "New Tab"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.state.new_right_tab_home();
                    this.right_search_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when_some(browser_url, |el, url| {
                el.child(self.menu_item_icon(
                    "rtm-copy-url",
                    IconName::Copy,
                    i18n::pick(lang, "复制页面链接", "Copy Page URL"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.copy_to_clipboard(url.clone(), copied_msg, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "rtm-close",
                IconName::X,
                i18n::pick(lang, "关闭标签页", "Close Tab"),
                p,
                cx.listener(move |this, _, window, cx| {
                    let _ = this.state.close_right_tab(&tid_close);
                    this.sync_browser_url_input_from_state(window, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when(has_others, |el| {
                el.child(self.menu_item_icon(
                    "rtm-close-others",
                    IconName::Minus,
                    i18n::pick(lang, "关闭其他标签页", "Close Other Tabs"),
                    p,
                    cx.listener(move |this, _, window, cx| {
                        this.state.close_other_right_tabs(&tid_others);
                        this.sync_browser_url_input_from_state(window, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .when(has_right, |el| {
                el.child(self.menu_item_icon(
                    "rtm-close-right",
                    IconName::ArrowRight,
                    i18n::pick(lang, "关闭右侧标签页", "Close Tabs to Right"),
                    p,
                    cx.listener(move |this, _, window, cx| {
                        this.state.close_right_tabs_to_right(&tid_right);
                        this.sync_browser_url_input_from_state(window, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_danger_icon(
                "rtm-close-all",
                IconName::Trash,
                i18n::pick(lang, "关闭全部标签页", "Close All Tabs"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.state.close_all_right_tabs();
                    this.sync_browser_url_input_from_state(window, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
    }
}

/// Reveals a local file or directory in the user's native OS file manager (`#13`, right-click menu on Right Sidebar Files).
/// Runs on a lightweight background thread so D-Bus/file manager calls never block the GPUI UI thread or leave zombies (`P1-9`).
fn reveal_in_system_file_manager(full_path: &str, is_dir: bool)
{
    let owned_path = full_path.to_owned();
    let _ = std::thread::Builder::new().name("akmux-reveal-file".into()).spawn(move || {
        #[cfg(not(target_os = "windows"))]
        let p = std::path::Path::new(&owned_path);
        #[cfg(target_os = "macos")]
        {
            let mut cmd = std::process::Command::new("open");
            if !is_dir {
                cmd.arg("-R");
            }
            cmd.arg("--").arg(p);
            let _ = cmd.status();
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let win_path = owned_path.replace('/', "\\");
            let mut cmd = std::process::Command::new("explorer.exe");
            if is_dir {
                cmd.arg(&win_path);
            } else {
                // Use raw_arg so `/select,"<path with spaces>"` is parsed properly by Explorer.
                let escaped = win_path.replace('"', "");
                cmd.raw_arg(format!("/select,\"{escaped}\""));
            }
            let _ = cmd.status();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let uri_opt = url::Url::from_file_path(p).ok().map(|u| u.to_string()).filter(|u| !u.contains(','));
            let dbus_ok = !is_dir
                && uri_opt.as_deref().is_some_and(|uri| {
                    std::process::Command::new("dbus-send")
                        .args([
                            "--session",
                            "--dest=org.freedesktop.FileManager1",
                            "--type=method_call",
                            "/org/freedesktop/FileManager1",
                            "org.freedesktop.FileManager1.ShowItems",
                            &format!("array:string:{uri}"),
                            "string:",
                        ])
                        .status()
                        .is_ok_and(|s| s.success())
                });
            if !dbus_ok {
                let open_dir = if is_dir { p } else { p.parent().unwrap_or(p) };
                let _ = std::process::Command::new("xdg-open").arg("--").arg(open_dir).status();
            }
        }
    });
}

fn join_host_path(cwd: &str, rel_path: &str) -> String
{
    if cwd.is_empty() {
        return rel_path.to_owned();
    }
    let is_win = cwd.contains('\\') || (cwd.as_bytes().get(1) == Some(&b':') && cwd.as_bytes()[0].is_ascii_alphabetic());
    if is_win {
        let base = cwd.trim_end_matches(['/', '\\']);
        let rel = rel_path.trim_start_matches(['/', '\\']).replace('/', "\\");
        format!("{base}\\{rel}")
    } else {
        format!("{}/{}", cwd.trim_end_matches('/'), rel_path.trim_start_matches('/'))
    }
}
