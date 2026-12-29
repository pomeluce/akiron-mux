//! Settings → Connections (`#17`, `#20`):
//! Calm ChatGPT-style grouped hairline cards for Hosts, tabbed Connect & Pair panel (SSH / E2EE URI / Mobile QR),
//! and Authorized Mobile Devices.

use akmux_protocol::*;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(super) fn render_settings_hosts(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let add_tab = self.connections_add_tab;

        // ---- Card 1: Connected Hosts (grouped hairline rows) ----
        let mut hosts_card = self.settings_card(p);
        for (idx, host) in self.state.hosts.iter().enumerate() {
            if idx > 0 {
                hosts_card = hosts_card.child(self.setting_divider(p));
            }
            let hid = host.host_id.clone();
            let hid_rm = host.host_id.clone();
            let hname = i18n::host_display_name(lang, Some(host));
            let hname_rm = hname.clone();
            let hsub = i18n::host_subtitle(lang, host);
            let is_active = hid == self.state.active_host_id;
            let is_local = host.kind == HostKind::Local;
            let dot_col = match host.status {
                HostStatus::Online => p.status_ok,
                HostStatus::Connecting | HostStatus::NeedsAttention => p.status_warn,
                HostStatus::Offline | HostStatus::OfflinePaused => p.status_error,
            };

            hosts_card = hosts_card.child(
                div()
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
                            .child(div().w(px(8.)).h(px(8.)).rounded_full().flex_shrink_0().bg(rgb(dot_col)))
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
                                            .gap_2()
                                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(hname))
                                            .when(is_active, |el| {
                                                el.child(
                                                    div()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(rgb(p.sidebar_bg))
                                                        .border_1()
                                                        .border_color(rgb(p.border))
                                                        .text_size(px(10.5))
                                                        .text_color(rgb(p.status_ok))
                                                        .child(match lang {
                                                            Language::ZhCn => "当前连接",
                                                            Language::English => "Active",
                                                        }),
                                                )
                                            }),
                                    )
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(hsub)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when(!is_active, |el| {
                                el.child(self.secondary_btn(
                                    SharedString::from(format!("host-use-{hid}")),
                                    i18n::text(lang, "host.set_active"),
                                    p,
                                    cx.listener(move |this, _, _, cx| {
                                        let _ = this.state.switch_host(&hid);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(!is_local, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("host-rm-{hid_rm}")))
                                        .h(px(30.))
                                        .px_3()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .bg(rgb(p.secondary_btn_bg))
                                        .border_1()
                                        .border_color(rgb(p.secondary_btn_border))
                                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.status_error))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.active_overlay = ActiveOverlay::ConfirmRemoveHost {
                                                host_id: hid_rm.clone(),
                                                display_name: hname_rm.clone(),
                                            };
                                            cx.notify();
                                        }))
                                        .child(i18n::text(lang, "host.remove")),
                                )
                            }),
                    ),
            );
        }

        // ---- Card 2: Unified Tabbed Add Connection / Pairing Card (`WSL` | `SSH` | `E2EE 配对码` | `移动端扫码`) ----
        let tab_bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(self.seg_btn(
                "conn-tab-wsl",
                "WSL",
                add_tab == 3,
                p,
                cx.listener(|t, _, _, cx| {
                    t.connections_add_tab = 3;
                    if cfg!(windows) && t.state.wsl_distros.is_empty() {
                        t.spawn_wsl_discovery(cx);
                    }
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "conn-tab-ssh",
                match lang {
                    Language::ZhCn => "SSH 隧道",
                    Language::English => "SSH Tunnel",
                },
                add_tab == 0,
                p,
                cx.listener(|t, _, _, cx| {
                    t.connections_add_tab = 0;
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "conn-tab-uri",
                match lang {
                    Language::ZhCn => "配对码连接主机",
                    Language::English => "Pair Host (E2EE)",
                },
                add_tab == 1,
                p,
                cx.listener(|t, _, _, cx| {
                    t.connections_add_tab = 1;
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "conn-tab-qr",
                match lang {
                    Language::ZhCn => "移动端扫码配对",
                    Language::English => "Mobile QR Pairing",
                },
                add_tab == 2,
                p,
                cx.listener(|t, _, _, cx| {
                    t.connections_add_tab = 2;
                    cx.notify();
                }),
            ));

        let mut connect_card = self.settings_card(p).child(tab_bar).child(self.setting_divider(p));

        match add_tab {
            3 => {
                connect_card = connect_card.child(self.render_wsl_connections_tab(p, cx));
            }
            0 => {
                connect_card = connect_card
                    .child(
                        div()
                            .flex()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                        Language::ZhCn => "SSH 目标（user@host 或 ~/.ssh/config 别名）",
                                        Language::English => "SSH Target (user@host or ~/.ssh/config alias)",
                                    }))
                                    .child(Input::new(&self.ssh_target_input)),
                            )
                            .child(
                                div()
                                    .w(px(180.))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                        Language::ZhCn => "远端 akmuxd 路径（可选）",
                                        Language::English => "Remote akmuxd binary",
                                    }))
                                    .child(Input::new(&self.ssh_bin_input)),
                            ),
                    )
                    .child(div().flex().justify_end().child(self.primary_btn(
                        "btn-connect-ssh",
                        i18n::text(lang, "set.host.connect_ssh"),
                        p,
                        cx.listener(|this, _, window, cx| {
                            let target = this.ssh_target_input.read(cx).value().trim().to_owned();
                            let bin = this.ssh_bin_input.read(cx).value().trim().to_owned();
                            if !target.is_empty() {
                                let bin_opt = if bin.is_empty() { None } else { Some(bin.as_str()) };
                                if this.state.add_ssh_host(&target, bin_opt).is_ok() {
                                    this.ssh_target_input.update(cx, |i, cx| i.set_value("", window, cx));
                                    this.ssh_bin_input.update(cx, |i, cx| i.set_value("", window, cx));
                                }
                                cx.notify();
                            }
                        }),
                    )));
            }
            1 => {
                connect_card = connect_card
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                Language::ZhCn => "端到端加密配对链接 (Noise_IK URI)",
                                Language::English => "E2EE Pairing URI (Noise_IK)",
                            }))
                            .child(Input::new(&self.pair_uri_input)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                        Language::ZhCn => "本机显示名称",
                                        Language::English => "Client Device Name",
                                    }))
                                    .child(Input::new(&self.pair_device_name_input)),
                            )
                            .child(self.primary_btn(
                                "btn-pair-uri",
                                i18n::text(lang, "set.host.pair_btn"),
                                p,
                                cx.listener(|this, _, window, cx| {
                                    let uri = this.pair_uri_input.read(cx).value().trim().to_owned();
                                    let name = this.pair_device_name_input.read(cx).value().trim().to_owned();
                                    let dev = if name.is_empty() { "AkironMux Desktop".into() } else { name };
                                    if !uri.is_empty() && this.state.pair_remote_host_from_uri(&uri, &dev).is_ok() {
                                        this.pair_uri_input.update(cx, |i, cx| i.set_value("", window, cx));
                                    }
                                    cx.notify();
                                }),
                            )),
                    );
            }
            _ => {
                connect_card = connect_card.child(
                    div()
                        .flex()
                        .items_end()
                        .gap_2p5()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                    Language::ZhCn => "中继地址（可选，留空仅局域网/Tailscale 直连）",
                                    Language::English => "Relay URL (optional; leave blank for LAN / Tailscale direct)",
                                }))
                                .child(Input::new(&self.relay_url_input)),
                        )
                        .child(self.primary_btn(
                            "btn-gen-pairing-qr",
                            i18n::text(lang, "remote.generate_qr"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let relay = this.relay_url_input.read(cx).value().trim().to_owned();
                                let relay_opt = if relay.is_empty() { None } else { Some(relay) };
                                let _ = this.state.create_pairing_offer(relay_opt);
                                cx.notify();
                            }),
                        )),
                );

                if let Some(matrix) = &self.state.pairing_qr_matrix {
                    let secs = self.state.pairing_seconds_remaining().unwrap_or(0);
                    let uri_copy = self.state.active_pairing_uri.clone().unwrap_or_default();
                    let mut grid = div().p_2().rounded_xl().bg(rgb(0xFFFFFF)).flex().flex_col();
                    for row in matrix {
                        let mut line = div().flex().flex_row();
                        for &dark in row {
                            line = line.child(div().w(px(4.)).h(px(4.)).bg(if dark { rgb(0x111111) } else { rgb(0xFFFFFF) }));
                        }
                        grid = grid.child(line);
                    }
                    connect_card = connect_card.child(
                        div()
                            .p_3()
                            .rounded_xl()
                            .bg(rgb(p.sidebar_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(grid)
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text_primary))
                                            .child(format!("{}{secs}s", i18n::text(lang, "set.host.expires_in"))),
                                    )
                                    .child(div().flex().child(self.secondary_btn(
                                        "btn-copy-pairing-uri",
                                        i18n::text(lang, "set.host.copy_uri"),
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.copy_to_clipboard(uri_copy.clone(), copied_msg, cx);
                                        }),
                                    ))),
                            ),
                    );
                }
            }
        }

        // ---- Card 3: Authorized Devices ----
        let mut dev_card = self.settings_card(p);
        if self.state.authorized_devices.is_empty() {
            dev_card = dev_card.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "暂无已授权的远程或移动端设备。",
                Language::English => "No authorized remote or mobile devices yet.",
            }));
        } else {
            for (idx, dev) in self.state.authorized_devices.iter().enumerate() {
                if idx > 0 {
                    dev_card = dev_card.child(self.setting_divider(p));
                }
                let did = dev.device_id.clone();
                let dname = dev.device_name.clone();
                dev_card = dev_card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_primary))
                                        .truncate()
                                        .child(format!("{} ({})", dev.device_name, dev.device_platform)),
                                )
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(format!(
                                    "Push: {} · {}",
                                    if dev.push_registered {
                                        i18n::text(lang, "state.on")
                                    } else {
                                        i18n::text(lang, "state.off")
                                    },
                                    dev.last_seen_at.as_deref().unwrap_or("-")
                                ))),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("btn-revoke-{did}")))
                                .h(px(30.))
                                .px_3()
                                .rounded_lg()
                                .cursor_pointer()
                                .bg(rgb(p.secondary_btn_bg))
                                .border_1()
                                .border_color(rgb(p.secondary_btn_border))
                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.status_error))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_overlay = ActiveOverlay::ConfirmRevokeDevice {
                                        device_id: did.clone(),
                                        device_name: dname.clone(),
                                    };
                                    cx.notify();
                                }))
                                .child(i18n::text(lang, "remote.revoke")),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.connections")),
            )
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "已连接主机",
                    Language::English => "Connected Hosts",
                },
                p,
            ))
            .child(hosts_card)
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "添加连接与配对",
                    Language::English => "Add Connection & Pairing",
                },
                p,
            ))
            .child(connect_card)
            .child(self.settings_section_heading(&format!("{} ({})", i18n::text(lang, "remote.authorized_devices"), self.state.authorized_devices.len()), p))
            .child(dev_card)
    }
}
