//! Sidebar Discovered Native CLI History collapsible section (`8d`).

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::surface::SidebarSurface;
use crate::i18n;
use crate::state::SidebarProjection;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_sidebar_discovered(&self, proj: &SidebarProjection, active_tid: Option<&str>, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let sb = SidebarSurface::resolve(p, self.state.preferences.translucent_sidebar);
        let disc_count = proj.discovered_threads.len();
        let mut discovered_section = div().flex().flex_col().gap_0p5();
        if disc_count > 0 {
            discovered_section = discovered_section.child(
                div()
                    .h(px(30.))
                    .px_2()
                    .mt_1()
                    .rounded_lg()
                    .hover(move |s| s.bg(sb.hover_bg))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id("discovered-toggle")
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(sb.text_secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.toggle_discovered_expanded();
                                cx.notify();
                            }))
                            .child(lucide(
                                if self.state.discovered_expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                13.,
                                p.text_secondary,
                            ))
                            .child(format!("{} ({disc_count})", i18n::text(lang, "nav.discovered_inbox"))),
                    )
                    .child(
                        div()
                            .id("btn-discovered-more")
                            .relative()
                            .p_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |s| s.bg(sb.icon_hover_bg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_overlay = ActiveOverlay::DiscoveredSectionMenu {
                                    anchor_key: "sidebar-discovered-more".into(),
                                };
                                cx.notify();
                            }))
                            .child(self.anchor_tracker("sidebar-discovered-more"))
                            .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                    ),
            );
            if self.state.discovered_expanded {
                for (gidx, grp) in proj.discovered_groups.iter().enumerate() {
                    let gkey = grp.cwd.clone();
                    let gkey_toggle = gkey.clone();
                    let expanded = self.state.expanded_discovered_groups.contains(&gkey);
                    let promote_cwd = grp.cwd.clone();
                    let can_promote = !promote_cwd.is_empty();
                    let menu_cwd = grp.cwd.clone();
                    let menu_folder_name = grp.folder_name.clone();
                    let anchor_key = format!("disc-grp-menu-{gidx}");
                    let anchor_click = anchor_key.clone();

                    discovered_section = discovered_section.child(
                        div()
                            .h(px(30.))
                            .px_2()
                            .rounded_lg()
                            .hover(move |s| s.bg(sb.hover_bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .id(SharedString::from(format!("disc-grp-{gidx}")))
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.toggle_discovered_group_expanded(&gkey_toggle);
                                        cx.notify();
                                    }))
                                    .child(lucide(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }, 13., p.text_secondary))
                                    .child(lucide(if expanded { IconName::FolderOpen } else { IconName::Folder }, 13., p.text_secondary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(sb.text_secondary)
                                            .truncate()
                                            .child(format!("{} ({})", grp.folder_name, grp.threads.len())),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .when(can_promote, |el| {
                                        el.child(
                                            div()
                                                .id(SharedString::from(format!("disc-promote-{gidx}")))
                                                .p_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(sb.icon_hover_bg))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let _ = this.state.register_project(&promote_cwd, None);
                                                    cx.notify();
                                                }))
                                                .child(lucide(IconName::Plus, 13., p.text_secondary)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("disc-grp-menu-{gidx}")))
                                            .relative()
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(sb.icon_hover_bg))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_overlay = ActiveOverlay::DiscoveredGroupMenu {
                                                    cwd: menu_cwd.clone(),
                                                    folder_name: menu_folder_name.clone(),
                                                    anchor_key: anchor_click.clone(),
                                                };
                                                cx.notify();
                                            }))
                                            .child(self.anchor_tracker(anchor_key))
                                            .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                                    ),
                            ),
                    );
                    if expanded {
                        for t in &grp.threads {
                            discovered_section = discovered_section.child(self.render_thread_row(t, active_tid, 1, p, cx));
                        }
                    }
                }
            }
        }
        discovered_section
    }
}
