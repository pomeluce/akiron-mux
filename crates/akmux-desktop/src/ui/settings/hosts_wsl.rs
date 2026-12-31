//! Settings → Connections → WSL tab: ChatGPT-style WSL2 distro list with one-click toggle switches.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::client::{discover_wsl_distros, WslHostAdapter};
use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn spawn_wsl_discovery(&mut self, cx: &mut Context<Self>)
    {
        if self.state.wsl_discovery_loading {
            return;
        }
        self.state.wsl_discovery_loading = true;
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { discover_wsl_distros() }).await;
            let _ = this.update(cx, |app, cx| {
                app.state.wsl_discovery_loading = false;
                match res {
                    Ok(list) => app.state.wsl_distros = list,
                    Err(err) => {
                        let msg = i18n::format_user_error(&err, app.state.language);
                        app.state.push_toast(ToastLevel::Warning, msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn toggle_wsl_distro_connection(&mut self, distro: String, enable: bool, silent: bool, cx: &mut Context<Self>)
    {
        if !enable {
            self.state.wsl_connecting_distros.remove(&distro);
            self.state.disconnect_wsl_distro(&distro);
            cx.notify();
            return;
        }
        if self.state.is_wsl_distro_connected(&distro) || self.state.wsl_connecting_distros.contains(&distro) {
            return;
        }
        let hid_pre = crate::client::wsl_host_id_for_distro(&distro);
        self.state.ensure_connecting_host_placeholder(&hid_pre);
        self.state.wsl_connecting_distros.insert(distro.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let d = distro.clone();
            let res = cx.background_executor().spawn(async move { WslHostAdapter::connect(&d) }).await;
            let _ = this.update(cx, |app, cx| {
                // Respect user toggling the distro OFF while the connection was still in flight.
                if !app.state.wsl_connecting_distros.remove(&distro) {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(adapter) => {
                        let should_restore_active = app.state.register_connected_wsl_host(&distro, Arc::new(adapter));
                        if should_restore_active {
                            let hid = crate::client::wsl_host_id_for_distro(&distro);
                            app.switch_to_host_async(&hid, true, cx);
                        }
                        if !silent {
                            let msg = match app.state.language {
                                Language::ZhCn => format!("已接入 WSL {distro}"),
                                Language::English => format!("Connected WSL {distro}"),
                            };
                            app.state.push_toast(ToastLevel::Success, msg);
                        }
                    }
                    Err(err) => {
                        let hid = crate::client::wsl_host_id_for_distro(&distro);
                        app.state.clear_pending_restore_host_if(&hid);
                        app.state.mark_host_offline(&hid);
                        let msg = match app.state.language {
                            Language::ZhCn => format!("WSL {distro} 启动接入失败：{}", i18n::format_user_error(&err, Language::ZhCn)),
                            Language::English => format!("Failed to connect WSL {distro}: {}", i18n::format_user_error(&err, Language::English)),
                        };
                        app.state.push_toast(ToastLevel::Error, msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn connect_ssh_host_async(&mut self, target: String, remote_bin: Option<String>, silent: bool, cx: &mut Context<Self>)
    {
        let clean = target.trim().to_owned();
        if clean.is_empty() || self.state.ssh_connecting_targets.contains(&clean) {
            return;
        }
        let hid = format!("ssh:{clean}");
        if self.state.clients.contains_key(&hid) {
            return;
        }
        self.state.ensure_connecting_host_placeholder(&hid);
        self.state.ssh_connecting_targets.insert(clean.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let t = clean.clone();
            let b = remote_bin.clone();
            let res = cx
                .background_executor()
                .spawn(async move { crate::client::SshTunnelHostAdapter::connect(&t, b.as_deref()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.ssh_connecting_targets.remove(&clean);
                match res {
                    Ok(adapter) => {
                        let should_activate = app.state.register_connected_ssh_host(&clean, remote_bin.clone(), Arc::new(adapter));
                        if should_activate {
                            app.switch_to_host_async(&hid, true, cx);
                        }
                        if !silent {
                            let msg = match app.state.language {
                                Language::ZhCn => format!("已连接远程主机 {clean}"),
                                Language::English => format!("Connected remote host {clean}"),
                            };
                            app.state.push_toast(ToastLevel::Success, msg);
                        }
                    }
                    Err(err) => {
                        app.state.clear_pending_restore_host_if(&hid);
                        app.state.mark_host_offline(&hid);
                        let msg = match app.state.language {
                            Language::ZhCn => format!("远程主机 {clean} 连接失败：{}", i18n::format_user_error(&err, Language::ZhCn)),
                            Language::English => format!("Failed to connect {clean}: {}", i18n::format_user_error(&err, Language::English)),
                        };
                        app.state.push_toast(ToastLevel::Error, msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_wsl_connections_tab(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let is_windows = cfg!(windows);
        let loading = self.state.wsl_discovery_loading;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_secondary)).child(if is_windows {
                match lang {
                    Language::ZhCn => "开启后将自动在对应 WSL 发行版中启动 akmuxd 并接入其已安装的智能体与项目。",
                    Language::English => "Toggle a WSL distribution on to start akmuxd inside it and access its installed agents and projects.",
                }
            } else {
                match lang {
                    Language::ZhCn => "WSL 本地发行版接入仅在 Windows 桌面端可用；Linux / macOS 请使用 SSH 隧道或配对码连接。",
                    Language::English => "Local WSL distribution onboarding is available on Windows Desktop; use SSH Tunnel or E2EE Pairing on Linux / macOS.",
                }
            }))
            .when(is_windows, |el| {
                el.child(self.secondary_btn(
                    "btn-refresh-wsl-distros",
                    if loading {
                        match lang {
                            Language::ZhCn => "检测中…",
                            Language::English => "Scanning…",
                        }
                    } else {
                        i18n::text(lang, "inspector.refresh")
                    },
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.spawn_wsl_discovery(cx);
                        cx.notify();
                    }),
                ))
            });

        let mut body = div().flex().flex_col().gap_2().child(header);

        if !is_windows {
            return body;
        }

        if self.state.wsl_distros.is_empty() {
            body = body.child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(lucide(IconName::Terminal, 14., p.text_secondary))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(if loading {
                        match lang {
                            Language::ZhCn => "正在扫描本机已安装的 WSL 发行版…",
                            Language::English => "Scanning installed WSL distributions…",
                        }
                    } else {
                        match lang {
                            Language::ZhCn => "未检测到可用的 WSL 发行版，请确认已安装 WSL2 并点击刷新。",
                            Language::English => "No WSL distributions detected. Ensure WSL2 is installed and click Refresh.",
                        }
                    })),
            );
            return body;
        }

        let mut list = div()
            .rounded_xl()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .px_3()
            .py_1()
            .flex()
            .flex_col();

        for (idx, distro) in self.state.wsl_distros.iter().enumerate() {
            if idx > 0 {
                list = list.child(self.setting_divider(p));
            }
            let connected = self.state.is_wsl_distro_connected(&distro.name);
            let connecting = self.state.wsl_connecting_distros.contains(&distro.name);
            let name_toggle = distro.name.clone();
            let status_text = if connecting {
                match lang {
                    Language::ZhCn => "正在启动并接入…",
                    Language::English => "Starting & connecting…",
                }
            } else if connected {
                match lang {
                    Language::ZhCn => "已接入",
                    Language::English => "Connected",
                }
            } else if distro.is_running {
                match lang {
                    Language::ZhCn => "运行中 · 未接入",
                    Language::English => "Running · Disconnected",
                }
            } else {
                match lang {
                    Language::ZhCn => "已停止 · 开启后自动启动",
                    Language::English => "Stopped · Starts when enabled",
                }
            };
            let dot_color = if connected {
                p.status_ok
            } else if connecting || distro.is_running {
                p.status_warn
            } else {
                p.border_strong
            };

            list = list.child(
                div()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().flex_shrink_0().bg(rgb(dot_color)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text_primary))
                                                    .truncate()
                                                    .child(distro.name.clone()),
                                            )
                                            .when_some(distro.version, |el, ver| {
                                                el.child(
                                                    div()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(rgb(p.card_bg))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .text_size(px(10.))
                                                        .text_color(rgb(p.text_secondary))
                                                        .child(format!("WSL {ver}")),
                                                )
                                            }),
                                    )
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(status_text)),
                            ),
                    )
                    .child(self.toggle_btn(
                        SharedString::from(format!("tg-wsl-{}", distro.name)),
                        connected || connecting,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_wsl_distro_connection(name_toggle.clone(), !(connected || connecting), false, cx);
                        }),
                    )),
            );
        }

        body.child(list)
    }
}
