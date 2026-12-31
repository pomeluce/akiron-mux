//! Host picker popover, Search Palette modal, and Edit Project modal (`#3`, `D3`, `D7`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::SettingsSection;
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Clean Host Picker showing ONLY host name + live status dot + checkmark (`#3`).
    pub(in crate::ui) fn overlay_host_picker(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let mut box_el = self.popover_card(240., p).child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_secondary))
                .child(i18n::text(lang, "host.switch_title")),
        );

        for host in &self.state.hosts {
            let hid = host.host_id.clone();
            let active = hid == self.state.active_host_id;
            let title = i18n::host_display_name(lang, Some(host));
            let is_connecting = host.status == HostStatus::Connecting;
            let dot_col = match host.status {
                HostStatus::Online => p.status_ok,
                HostStatus::Connecting => p.accent_bg,
                _ => p.status_error,
            };
            box_el = box_el.child(
                div()
                    .id(SharedString::from(format!("hp-{hid}")))
                    .h(px(34.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.state.clients.contains_key(&hid) {
                            this.switch_to_host_async(&hid, false, cx);
                        } else if let Some(distro) = hid.strip_prefix("wsl:") {
                            this.toggle_wsl_distro_connection(distro.to_owned(), true, false, cx);
                        } else if let Some(target) = hid.strip_prefix("ssh:") {
                            let bin = this
                                .state
                                .preferences
                                .saved_ssh_hosts
                                .iter()
                                .find(|s| s.target == target)
                                .and_then(|s| s.remote_bin.clone());
                            this.connect_ssh_host_async(target.to_owned(), bin, false, cx);
                        }
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(if is_connecting {
                                icons::lucide(IconName::LoaderCircle, 12., p.accent_bg).into_any_element()
                            } else {
                                div().w(px(7.)).h(px(7.)).rounded_full().flex_shrink_0().bg(rgb(dot_col)).into_any_element()
                            })
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(title)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .when(is_connecting, |el| {
                                el.child(div().text_size(px(10.5)).text_color(rgb(p.text_secondary)).child(match lang {
                                    i18n::Language::ZhCn => "连接中…",
                                    i18n::Language::English => "Connecting…",
                                }))
                            })
                            .when(active, |el| el.child(icons::lucide(IconName::Check, 13., p.accent_bg))),
                    ),
            );
        }

        box_el.child(
            div()
                .id("btn-hp-manage")
                .mt_1()
                .px_2p5()
                .py_1p5()
                .rounded_lg()
                .cursor_pointer()
                .border_t_1()
                .border_color(rgb(p.border))
                .hover(|s| s.bg(rgb(p.hover_bg)))
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.state.open_settings(Some(SettingsSection::Connections));
                    cx.notify();
                }))
                .child(icons::lucide(IconName::Plus, 12., p.text_secondary))
                .child(i18n::text(lang, "nav.manage_hosts")),
        )
    }

    pub(in crate::ui) fn overlay_search_palette(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.search_input.read(cx).value().to_string();
        let hits = self.state.search_threads(&query);
        let mut rows = div().id("search-hits-scroll").max_h(px(320.)).overflow_y_scroll().flex().flex_col().gap_1();
        for t in hits.into_iter().take(16) {
            let tid = t.id.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("search-hit-{tid}")))
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_to_thread(&tid, window, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(icons::agent_icon(t.agent, 14., p))
                            .child(div().text_xs().text_color(rgb(p.text_primary)).truncate().child(t.title)),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(t.agent.display_name())),
            );
        }
        let title = format!("{} ({})", i18n::text(lang, "nav.search_title"), i18n::shortcut_label("K"));
        self.modal_box(560., &title, p, cx).child(Input::new(&self.search_input)).child(rows)
    }

    pub(in crate::ui) fn overlay_edit_project_alias(&self, project_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let proj_path = self.state.projects.iter().find(|pr| pr.id == project_id).map(|pr| pr.root_path.clone()).unwrap_or_default();
        self.modal_box(460., i18n::text(lang, "modal.edit_project_alias"), p, cx)
            .when(!proj_path.is_empty(), |el| {
                el.child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(proj_path))
            })
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "modal.project_alias_label")))
            .child(Input::new(&self.project_alias_input))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_secondary))
                    .child(i18n::pick(lang, "留空将恢复为目录原始名称。", "Leave blank to revert to the directory name.")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-edit-alias-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-edit-alias-save",
                        i18n::text(lang, "action.save"),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.submit_edit_project_alias(&project_id, cx);
                        }),
                    )),
            )
    }

    pub(in crate::ui) fn overlay_edit_project_hook(&self, project_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let proj_name = self
            .state
            .projects
            .iter()
            .find(|pr| pr.id == project_id)
            .map(|pr| pr.alias.clone().unwrap_or_else(|| pr.name.clone()))
            .unwrap_or_default();
        self.modal_box(480., i18n::text(lang, "modal.edit_project_hook"), p, cx)
            .when(!proj_name.is_empty(), |el| {
                el.child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(proj_name))
            })
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "modal.project_hook_label")))
            .child(Input::new(&self.project_hook_input))
            .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(i18n::pick(
                lang,
                "创建新的隔离 Git Worktree 时自动在工作目录中执行（如 pnpm install），留空则不执行。",
                "Executed automatically inside newly created Git Worktrees (e.g. pnpm install). Leave blank to disable.",
            )))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-edit-hook-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-edit-hook-save",
                        i18n::text(lang, "action.save"),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.submit_edit_project_hook(&project_id, cx);
                        }),
                    )),
            )
    }
}
