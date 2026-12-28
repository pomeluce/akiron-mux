//! Settings → Models & Providers (`#18`, `#19`):
//! - No redundant top-right "Go to Agents" button; displays strictly enabled Agents backed by SQLite DB (`akmuxd.db`)
//! - Complete v2-style 4-tab Workbench: `配置` (split list + full inline editor), `预览与应用`, `备份与还原`, `原生导入`.

mod vault_backups;

use akmux_protocol::*;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::{SettingsSection, WorkspaceState};
use crate::theme::NeutralPalette;
use crate::ui::icons::agent_icon;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_settings_providers(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");

        // Strictly enabled Agents on the selected Settings Host (`#18`)
        let target_enabled_agents: Vec<AgentKind> = self
            .state
            .hosts
            .iter()
            .find(|h| h.host_id == self.state.settings_provider_host_id)
            .map(|h| h.enabled_agents.clone())
            .unwrap_or_else(|| self.state.enabled_agents.clone());

        let selected_agent = if target_enabled_agents.contains(&self.state.settings_provider_agent) {
            Some(self.state.settings_provider_agent)
        } else {
            target_enabled_agents.first().copied()
        };

        // Optional Host switcher (shown when multiple hosts are connected)
        let mut host_row = div().flex().flex_wrap().gap_1p5();
        if self.state.hosts.len() > 1 {
            for host in &self.state.hosts {
                let hid = host.host_id.clone();
                let active = hid == self.state.settings_provider_host_id;
                let hname = i18n::host_display_name(lang, Some(host));
                host_row = host_row.child(self.seg_btn(
                    SharedString::from(format!("prov-host-{hid}")),
                    &hname,
                    active,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.select_settings_provider_host(&hid, false);
                        this.provider_ui.creating_new = false;
                        this.provider_ui.editor_loaded_key.clear();
                        cx.notify();
                    }),
                ));
            }
        }

        // Vault Status bar (only expanded when locked/unavailable; compact status otherwise)
        let vault_locked = !self.state.vault_status.unlocked && self.state.vault_status.mode == HostVaultMode::HostVault;
        let vault_unavailable = self.state.vault_status.mode == HostVaultMode::Unavailable;
        let vault_card = div()
            .px_3p5()
            .py_2p5()
            .rounded_xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(if vault_unavailable {
                rgb(p.status_error)
            } else if vault_locked {
                rgb(p.status_warn)
            } else {
                rgb(p.border)
            })
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(format!(
                        "{}: {} · {}",
                        i18n::text(lang, "set.prov.vault"),
                        i18n::vault_mode_label(lang, self.state.vault_status.mode),
                        if self.state.vault_status.unlocked {
                            i18n::text(lang, "set.prov.unlocked")
                        } else {
                            i18n::text(lang, "set.prov.locked")
                        }
                    )))
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(rgb(p.sidebar_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(10.5))
                            .text_color(rgb(p.text_secondary))
                            .child("SQLite DB"),
                    ),
            )
            .when_some(
                self.state.vault_status.detail.as_deref().filter(|d| !d.trim().is_empty() && vault_unavailable),
                |el, detail| el.child(div().text_xs().text_color(rgb(p.status_error)).child(detail.to_owned())),
            )
            .when(vault_locked, |el| {
                el.child(div().flex().gap_2().child(div().flex_1().child(Input::new(&self.vault_key_input))).child(self.primary_btn(
                    "btn-unlock-vault",
                    i18n::text(lang, "set.prov.unlock"),
                    p,
                    cx.listener(|this, _, window, cx| {
                        let k = this.vault_key_input.read(cx).value().trim().to_owned();
                        if !k.is_empty() && this.state.unlock_host_vault(k).is_ok() {
                            this.vault_key_input.update(cx, |i, cx| i.set_value("", window, cx));
                        }
                        cx.notify();
                    }),
                )))
            });

        // Clean heading WITHOUT redundant "前往智能体管理" top-right button (`#18`)
        let mut col = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.providers")),
            )
            .when(self.state.hosts.len() > 1, |el| el.child(host_row))
            .child(vault_card);

        let Some(selected_agent) = selected_agent else {
            return col.child(
                self.settings_card(p)
                    .child(div().text_sm().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "nav.no_enabled_agents")))
                    .child(div().flex().child(self.primary_btn(
                        "btn-prov-empty-goto-agents",
                        i18n::text(lang, "composer.manage_agents"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.state.open_settings(Some(SettingsSection::Agents));
                            cx.notify();
                        }),
                    ))),
            );
        };

        // Enabled Agent Selector Tabs (quiet ChatGPT neutral active pill)
        let mut agent_tabs = div().flex().flex_wrap().gap_1p5();
        for &agent in &target_enabled_agents {
            let active = agent == selected_agent;
            agent_tabs = agent_tabs.child(
                div()
                    .id(SharedString::from(format!("prov-agent-tab-{}", agent.key())))
                    .px_3()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if active { rgb(p.border_strong) } else { rgb(p.border) })
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.state.settings_provider_agent = agent;
                        this.state.pending_apply_preview = None;
                        this.state.pending_import_preview = None;
                        this.provider_ui.creating_new = false;
                        this.provider_ui.codex_json_mode = false;
                        this.provider_ui.selected_profile_id = None;
                        this.provider_ui.editor_loaded_key.clear();
                        let _ = this.state.refresh_provider_backups(agent);
                        this.sync_provider_workbench_editor(agent, window, cx);
                        cx.notify();
                    }))
                    .child(agent_icon(agent, 14., p))
                    .child(agent.display_name()),
            );
        }
        col = col.child(agent_tabs);

        let snap = self.state.provider_snapshots.iter().find(|s| s.agent == selected_agent).cloned();
        let host_info = self
            .state
            .hosts
            .iter()
            .find(|h| h.host_id == self.state.settings_provider_host_id)
            .or_else(|| self.state.active_host_info())
            .cloned();
        let login_cmd = host_info.as_ref().map(|h| WorkspaceState::official_cli_login_command(h, selected_agent));

        let Some(snap) = snap else {
            let err_hint = self.state.vault_status.detail.clone().unwrap_or_else(|| match lang {
                Language::ZhCn => "无法加载当前主机的供应商配置，请检查后台 akmuxd 状态或点击重试。".into(),
                Language::English => "Unable to load provider profiles from this Host. Check akmuxd status or retry.".into(),
            });
            return col.child(
                self.settings_card(p)
                    .child(div().text_xs().text_color(rgb(p.status_warn)).child(err_hint))
                    .child(div().flex().child(self.secondary_btn(
                        "btn-prov-retry",
                        i18n::text(lang, "set.prov.redetect"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            let _ = this.state.refresh_provider_snapshots(true);
                            cx.notify();
                        }),
                    ))),
            );
        };

        let agent = snap.agent;
        // CLI Status & Diagnostics bar
        let mut status_bar = self.settings_card(p).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(format!(
                                    "{} CLI {}",
                                    agent.display_name(),
                                    snap.detection.version.as_deref().unwrap_or(i18n::text(lang, "set.prov.not_detected")),
                                )))
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(rgb(p.sidebar_bg))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .child(i18n::provider_sync_label(lang, &snap.sync)),
                                ),
                        )
                        .when_some(login_cmd.clone(), |el, cmd| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .truncate()
                                    .child(format!("{}: `{cmd}`", i18n::text(lang, "settings.cli_login_hint"))),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .when_some(login_cmd, |el, cmd| {
                            el.child(self.secondary_btn(
                                "btn-copy-login-cmd",
                                i18n::text(lang, "set.prov.copy_login"),
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.copy_to_clipboard(cmd.clone(), copied_msg, cx);
                                }),
                            ))
                        })
                        .child(self.secondary_btn(
                            "btn-redetect-cli",
                            i18n::text(lang, "set.prov.redetect"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.refresh_provider_snapshots(true);
                                cx.notify();
                            }),
                        )),
                ),
        );

        for code in &snap.detection.warning_codes {
            status_bar = status_bar.child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.status_warn))
                    .text_xs()
                    .text_color(rgb(p.status_warn))
                    .child(i18n::diagnostic_message(lang, *code)),
            );
        }

        // v2 Workbench 4 Sub-Tabs (`配置` / `预览与应用` / `备份与还原` / `原生导入`, `#19`)
        let cur_tab = self.provider_ui.workbench_tab;
        let sub_tabs = div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(self.seg_btn(
                "prov-wb-tab-0",
                match lang {
                    Language::ZhCn => "配置",
                    Language::English => "Profiles",
                },
                cur_tab == 0,
                p,
                cx.listener(|t, _, _, cx| {
                    t.provider_ui.workbench_tab = 0;
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "prov-wb-tab-1",
                match lang {
                    Language::ZhCn => "预览与应用",
                    Language::English => "Preview & Apply",
                },
                cur_tab == 1,
                p,
                cx.listener(move |t, _, _, cx| {
                    t.provider_ui.workbench_tab = 1;
                    let pid = t.provider_ui.selected_profile_id.clone().or_else(|| {
                        t.state
                            .provider_snapshots
                            .iter()
                            .find(|s| s.agent == agent)
                            .and_then(|s| s.active_profile_id.clone().or_else(|| s.profiles.first().map(|pr| pr.id.clone())))
                    });
                    if let Some(pid) = pid {
                        let _ = t.state.preview_provider_apply(agent, &pid, None);
                    }
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "prov-wb-tab-2",
                &match lang {
                    Language::ZhCn => format!("备份与还原 ({})", self.state.provider_backups.len()),
                    Language::English => format!("Backups ({})", self.state.provider_backups.len()),
                },
                cur_tab == 2,
                p,
                cx.listener(move |t, _, _, cx| {
                    t.provider_ui.workbench_tab = 2;
                    let _ = t.state.refresh_provider_backups(agent);
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "prov-wb-tab-3",
                match lang {
                    Language::ZhCn => "原生导入",
                    Language::English => "Native Import",
                },
                cur_tab == 3,
                p,
                cx.listener(move |t, _, window, cx| {
                    t.provider_ui.workbench_tab = 3;
                    if let Ok(prev) = t.state.import_native_provider_preview(agent) {
                        t.provider_ui.import_name_input.update(cx, |i, cx| i.set_value(prev.suggested_name, window, cx));
                    }
                    cx.notify();
                }),
            ));

        let tab_body: AnyElement = match cur_tab {
            1 => self.render_provider_preview_tab(agent, p, cx).into_any_element(),
            2 => self.render_provider_backups_tab(agent, p, cx).into_any_element(),
            3 => self.render_provider_import_tab(agent, p, cx).into_any_element(),
            _ => self.render_provider_profiles_workbench(agent, &snap, p, cx).into_any_element(),
        };

        col.child(status_bar).child(sub_tabs).child(tab_body)
    }
}
