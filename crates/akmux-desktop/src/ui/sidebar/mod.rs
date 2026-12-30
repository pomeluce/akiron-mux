//! Left collapsible ChatGPT/Codex-style neutral sidebar with Lucide SVG icons,
//! anchored per-item context menus, collapsed-by-default discovered history,
//! and a full-width bottom Settings button (`4`, `8a`, `8b`, `8d`, `8e`).

mod discovered;
mod projects;
mod quota;
mod row;
mod sessions;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::{SettingsSection, ShellMode};
use crate::theme::{redact_for_streamer, NeutralPalette};
use crate::ui::icons::lucide;
use crate::ui::window_chrome::{translucent_sidebar_bg, MACOS_TRAFFIC_LIGHT_INSET_PX};
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_sidebar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let proj = self.state.sidebar_projection();
        let active_tid = self.state.active_thread.as_ref().map(|t| t.summary.id.clone());
        let active_host = self.state.active_host_info();
        let streamer = self.state.preferences.streamer_mode;
        let host_name = redact_for_streamer(&i18n::host_display_name(lang, active_host), streamer);
        let host_status = active_host.map(|h| h.status).unwrap_or(HostStatus::Online);
        let host_dot_color = match host_status {
            HostStatus::Online => p.status_ok,
            HostStatus::Connecting | HostStatus::NeedsAttention => p.status_warn,
            HostStatus::Offline | HostStatus::OfflinePaused => p.status_error,
        };

        let translucent = self.state.preferences.translucent_sidebar;
        let host_pill_bg = if translucent {
            let a = if p.is_dark { 0x8C } else { 0xA8 };
            rgba((p.card_bg << 8) | a)
        } else {
            rgb(p.card_bg)
        };

        // Top fixed header: Collapse button + Host Switcher Pill (`#7`).
        // Do NOT wrap interactive buttons in `WindowControlArea::Drag`: on Windows,
        // `WM_NCHITTEST` returns `HTCAPTION` and intercepts all clicks inside drag regions.
        let top_bar = div()
            .h(px(36.))
            .when(cfg!(target_os = "macos"), |el| el.pl(px(MACOS_TRAFFIC_LIGHT_INSET_PX)))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .id("btn-collapse-sidebar")
                    .w(px(30.))
                    .h(px(30.))
                    .rounded_lg()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.sidebar_collapsed = true;
                        cx.notify();
                    }))
                    .child(lucide(IconName::PanelLeft, 16., p.text_secondary)),
            )
            .child(
                div()
                    .id("btn-host-switcher")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(host_pill_bg)
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_overlay = match &this.active_overlay {
                            ActiveOverlay::HostPicker { anchor: "sidebar-host" } => ActiveOverlay::None,
                            _ => ActiveOverlay::HostPicker { anchor: "sidebar-host" },
                        };
                        cx.notify();
                    }))
                    .child(self.anchor_tracker("sidebar-host"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().flex_shrink_0().bg(rgb(host_dot_color)))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(host_name)),
                    )
                    .child(lucide(IconName::ChevronDown, 13., p.text_secondary)),
            );

        // Primary action rows: New Chat (pure action button, never persisted until sent), Search, Automations
        let action_rows = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .id("btn-new-thread")
                    .h(px(34.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let space = this.state.new_thread_draft.space;
                        let gid = this.state.new_thread_draft.group_id.clone();
                        let pid = this.state.new_thread_draft.project_id.clone();
                        this.switch_to_new_draft(space, gid, pid, window, cx);
                        this.active_overlay = ActiveOverlay::None;
                        this.composer_input.update(cx, |i, cx| i.focus(window, cx));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(lucide(IconName::SquarePen, 15., p.text_secondary))
                            .child(i18n::text(lang, "nav.new_thread")),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::shortcut_label("N"))),
            )
            .child(
                div()
                    .id("btn-search")
                    .h(px(34.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.active_overlay = ActiveOverlay::SearchPalette;
                        this.search_input.update(cx, |i, cx| {
                            i.set_value("", window, cx);
                            i.focus(window, cx);
                        });
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(lucide(IconName::Search, 15., p.text_secondary))
                            .child(i18n::text(lang, "nav.search")),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::shortcut_label("K"))),
            )
            .child(
                div()
                    .id("btn-automations-inbox")
                    .h(px(34.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .bg(if self.state.shell_mode == ShellMode::Automations {
                        rgb(p.active_bg)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_overlay = ActiveOverlay::None;
                        this.toggle_automations_preserving_scroll(cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(lucide(IconName::Clock, 15., p.text_secondary))
                            .child(i18n::text(lang, "nav.automations_inbox")),
                    )
                    .when(!self.state.automation_inbox.is_empty(), |el| {
                        el.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(rgb(p.active_bg))
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .child(format!("{}", self.state.automation_inbox.len())),
                        )
                    }),
            );

        let sessions_expanded = self.state.sidebar_order.sessions_expanded;
        let projects_expanded = self.state.sidebar_order.projects_expanded;
        let session_section = self.render_sidebar_sessions(&proj, active_tid.as_deref(), p, cx);
        let project_section = self.render_sidebar_projects(&proj, active_tid.as_deref(), p, cx);
        let discovered_section = self.render_sidebar_discovered(&proj, active_tid.as_deref(), p, cx);
        let quota_card = self.render_sidebar_official_quota(p, cx);

        let sidebar_bg = translucent_sidebar_bg(p, translucent);

        div()
            .w(px(264.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_between()
            .bg(sidebar_bg)
            .border_r_1()
            .border_color(rgb(p.border))
            .p_2p5()
            .gap_2()
            .child(top_bar)
            .child(action_rows)
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(self.state.enabled_agents.is_empty(), |el| {
                        el.child(
                            div()
                                .p_3()
                                .rounded_xl()
                                .bg(rgb(p.card_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "nav.no_enabled_agents")))
                                .child(self.primary_btn(
                                    "btn-sidebar-enable-agents",
                                    i18n::text(lang, "composer.manage_agents"),
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.open_settings(Some(SettingsSection::Agents));
                                        cx.notify();
                                    }),
                                )),
                        )
                    })
                    // 会话 Header: clickable collapse toggle + `[+]` New Session + `[⋯]` Session menu (`#3`, `#8`, `#16`, `#20`)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .pt_1()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_secondary))
                            .child(
                                div()
                                    .id("btn-toggle-sessions-section")
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.toggle_sessions_expanded();
                                        cx.notify();
                                    }))
                                    .child(lucide(
                                        if sessions_expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                                        12.,
                                        p.text_secondary,
                                    ))
                                    .child(i18n::text(lang, "nav.session_space")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .id("btn-session-new-chat")
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.switch_to_new_draft(ThreadSpace::Session, None, None, window, cx);
                                                this.active_overlay = ActiveOverlay::None;
                                                this.composer_input.update(cx, |i, cx| i.focus(window, cx));
                                                cx.notify();
                                            }))
                                            .child(lucide(IconName::Plus, 13., p.text_secondary)),
                                    )
                                    .child(
                                        div()
                                            .id("btn-session-more")
                                            .relative()
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_overlay = ActiveOverlay::SessionSectionMenu {
                                                    anchor_key: "sidebar-session-more".into(),
                                                };
                                                cx.notify();
                                            }))
                                            .child(self.anchor_tracker("sidebar-session-more"))
                                            .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                                    ),
                            ),
                    )
                    .when(sessions_expanded, |el| el.child(session_section))
                    // 项目 Header: clickable collapse toggle + `[+]` Folder Browser + `[⋯]` Project menu (`#8`, `#16`, `#20`)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .pt_2()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_secondary))
                            .child(
                                div()
                                    .id("btn-toggle-projects-section")
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.toggle_projects_expanded();
                                        cx.notify();
                                    }))
                                    .child(lucide(
                                        if projects_expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                                        12.,
                                        p.text_secondary,
                                    ))
                                    .child(i18n::text(lang, "nav.project_space")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .id("btn-add-project")
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_add_project_folder_browser(window, cx);
                                            }))
                                            .child(lucide(IconName::Plus, 13., p.text_secondary)),
                                    )
                                    .child(
                                        div()
                                            .id("btn-project-more")
                                            .relative()
                                            .p_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_overlay = ActiveOverlay::ProjectSectionMenu {
                                                    anchor_key: "sidebar-project-more".into(),
                                                };
                                                cx.notify();
                                            }))
                                            .child(self.anchor_tracker("sidebar-project-more"))
                                            .child(lucide(IconName::Ellipsis, 13., p.text_secondary)),
                                    ),
                            ),
                    )
                    .when(projects_expanded, |el| el.child(project_section))
                    .child(discovered_section),
            )
            // Bottom bar: full-width Settings button ONLY (theme toggle lives inside Settings → Appearance, `8b`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .when(host_status != HostStatus::Online, |el| {
                        el.child(
                            div()
                                .px_2p5()
                                .py_1p5()
                                .rounded_lg()
                                .bg(rgb(p.card_bg))
                                .border_1()
                                .border_color(rgb(p.status_warn))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .text_color(rgb(p.text_primary))
                                .child(i18n::host_status_label(lang, host_status))
                                .child(
                                    div()
                                        .id("btn-host-reconnect")
                                        .p_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let _ = this.state.refresh_active_host();
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::RefreshCw, 13., p.text_primary)),
                                ),
                        )
                    })
                    .when_some(quota_card, |el, card| el.child(card))
                    .child(
                        div().pt_2().border_t_1().border_color(rgb(p.border)).child(
                            div()
                                .id("btn-open-settings")
                                .w_full()
                                .h(px(36.))
                                .px_2p5()
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .text_color(rgb(p.text_primary))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_overlay = ActiveOverlay::None;
                                    this.ws_inputs_synced_host.clear();
                                    this.open_settings_preserving_scroll(None, cx);
                                }))
                                .child(lucide(IconName::Settings, 16., p.text_secondary))
                                .child(i18n::text(lang, "nav.settings")),
                        ),
                    ),
            )
    }
}
