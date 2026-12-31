//! Left sidebar top host switcher bar and ChatGPT-style host connecting/offline banner (`#32`).

use std::time::Duration;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::{redact_for_streamer, NeutralPalette};
use crate::ui::icons::lucide;
use crate::ui::window_chrome::MACOS_TRAFFIC_LIGHT_INSET_PX;
use crate::ui::{ActiveOverlay, AkironMuxApp};

fn spinning_loader(id: &'static str, size_px: f32, color_hex: u32, reduce_motion: bool) -> AnyElement
{
    let icon = Icon::new(IconName::LoaderCircle).size(px(size_px)).text_color(rgb(color_hex)).flex_shrink_0();
    if reduce_motion {
        icon.into_any_element()
    } else {
        icon.with_animation(id, Animation::new(Duration::from_millis(900)).repeat(), |el, delta| {
            el.rotate(radians(delta * std::f32::consts::TAU))
        })
        .into_any_element()
    }
}

impl AkironMuxApp
{
    pub(super) fn render_sidebar_top_bar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let active_host = self.state.active_host_info();
        let streamer = self.state.preferences.streamer_mode;
        let host_name = redact_for_streamer(&i18n::host_display_name(lang, active_host), streamer);
        let host_status = active_host.map(|h| h.status).unwrap_or(HostStatus::Online);
        let is_connecting = host_status == HostStatus::Connecting || self.state.host_loading;
        let reduce = self.state.preferences.effective_reduce_motion();
        let host_dot_color = match host_status {
            HostStatus::Online => p.status_ok,
            HostStatus::Connecting | HostStatus::NeedsAttention => p.status_warn,
            HostStatus::Offline | HostStatus::OfflinePaused => p.status_error,
        };

        let translucent = self.state.preferences.translucent_sidebar;
        let host_pill_bg = if translucent {
            let a = if cfg!(target_os = "windows") {
                if p.is_dark {
                    0x66
                } else {
                    0x88
                }
            } else if p.is_dark {
                0x8C
            } else {
                0xA8
            };
            rgba((p.card_bg << 8) | a)
        } else {
            rgb(p.card_bg)
        };

        let status_indicator: AnyElement = if is_connecting {
            spinning_loader("sb-host-top-spin", 12., p.accent_bg, reduce)
        } else {
            div().w(px(7.)).h(px(7.)).rounded_full().flex_shrink_0().bg(rgb(host_dot_color)).into_any_element()
        };

        // Top fixed header: Collapse button + Host Switcher Pill (`#7`, `#32`).
        // Do NOT wrap interactive buttons in `WindowControlArea::Drag`: on Windows,
        // `WM_NCHITTEST` returns `HTCAPTION` and intercepts all clicks inside drag regions.
        div()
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
                    .border_color(if is_connecting { rgba((p.accent_bg << 8) | 0x66) } else { rgb(p.border) })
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
                            .child(status_indicator)
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(host_name)),
                    )
                    .child(lucide(IconName::ChevronDown, 13., p.text_secondary)),
            )
    }

    pub(super) fn render_sidebar_host_status_banner(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<Div>
    {
        let active_host = self.state.active_host_info()?;
        let status = active_host.status;
        let lang = self.state.language;
        let reduce = self.state.preferences.effective_reduce_motion();

        if status == HostStatus::Connecting || (self.state.host_loading && self.state.active_host_from_cache) {
            let label = match lang {
                Language::ZhCn => "正在连接主机…",
                Language::English => "Connecting to host…",
            };
            let sub = if self.state.active_host_from_cache {
                Some(match lang {
                    Language::ZhCn => "已恢复上次会话列表",
                    Language::English => "Showing previous session list",
                })
            } else {
                None
            };
            return Some(
                div()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .bg(rgba((p.accent_bg << 8) | if p.is_dark { 0x1A } else { 0x12 }))
                    .border_1()
                    .border_color(rgba((p.accent_bg << 8) | 0x44))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(spinning_loader("sb-host-banner-spin", 13., p.accent_bg, reduce))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(label))
                            .when_some(sub, |el, s| el.child(div().text_size(px(10.5)).text_color(rgb(p.text_secondary)).truncate().child(s))),
                    ),
            );
        }

        if status == HostStatus::Online {
            return None;
        }

        let hid = active_host.host_id.clone();
        Some(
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
                .child(i18n::host_status_label(lang, status))
                .child(
                    div()
                        .id("btn-host-reconnect")
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(distro) = hid.strip_prefix("wsl:") {
                                if !this.state.is_wsl_distro_connected(distro) {
                                    this.toggle_wsl_distro_connection(distro.to_owned(), true, false, cx);
                                    return;
                                }
                            } else if let Some(target) = hid.strip_prefix("ssh:") {
                                if !this.state.clients.contains_key(&hid) {
                                    let bin = this
                                        .state
                                        .preferences
                                        .saved_ssh_hosts
                                        .iter()
                                        .find(|s| s.target == target)
                                        .and_then(|s| s.remote_bin.clone());
                                    this.connect_ssh_host_async(target.to_owned(), bin, false, cx);
                                    return;
                                }
                            }
                            let _ = this.state.refresh_active_host();
                            cx.notify();
                        }))
                        .child(lucide(IconName::RefreshCw, 13., p.text_primary)),
                ),
        )
    }
}
