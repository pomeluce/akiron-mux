//! Official account quota RPC loader, live periodic auto-refresh (`#41`), and compact sidebar trigger row (`#1`, `#25`, `#38`).

use std::time::{Duration, Instant};

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::surface::SidebarSurface;
use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

const QUOTA_AUTO_REFRESH_INTERVAL: Duration = Duration::from_secs(45);
const QUOTA_POPOVER_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const QUOTA_OPEN_STALE_AFTER: Duration = Duration::from_secs(15);

pub(super) fn quota_pct_color(pct: Option<u8>, p: NeutralPalette) -> u32
{
    match pct {
        Some(v) if v <= 15 => p.status_error,
        Some(v) if v <= 35 => p.status_warn,
        Some(_) => p.status_ok,
        None => p.text_secondary,
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn official_quota_agents(&self) -> Vec<AgentKind>
    {
        let mut out = Vec::new();
        for snap in &self.state.provider_snapshots {
            if self.state.enabled_agents.contains(&snap.agent)
                && snap.detection.installed
                && snap.auth.as_ref().is_some_and(|a| a.kind == ProviderAuthKind::Official)
                && matches!(snap.agent, AgentKind::Codex | AgentKind::Antigravity)
                && !out.contains(&snap.agent)
            {
                out.push(snap.agent);
            }
        }
        out
    }

    pub(in crate::ui) fn has_official_quota_agents(&self) -> bool
    {
        !self.official_quota_agents().is_empty()
    }

    pub(in crate::ui) fn ensure_official_quotas_loaded(&mut self, cx: &mut Context<Self>)
    {
        if !self.has_official_quota_agents() || self.state.official_quota.loading {
            return;
        }
        let active_host = self.state.active_host_id.clone();
        let host_changed = self.state.official_quota.fetched_host_id.as_deref() != Some(active_host.as_str());
        let popover_open = matches!(self.active_overlay, ActiveOverlay::OfficialQuotaPopover { .. });
        let interval = if popover_open { QUOTA_POPOVER_REFRESH_INTERVAL } else { QUOTA_AUTO_REFRESH_INTERVAL };
        let is_stale = self.state.official_quota.last_fetched_at.is_none_or(|ts| ts.elapsed() >= interval);
        let turn_triggered = self.state.official_quota.needs_refresh && self.state.official_quota.last_fetched_at.is_none_or(|ts| ts.elapsed() >= Duration::from_secs(5));
        if !host_changed && !is_stale && !turn_triggered {
            return;
        }
        self.state.official_quota.needs_refresh = false;
        let force = turn_triggered || popover_open;
        self.refresh_official_quotas_async(force, cx);
    }

    pub(in crate::ui) fn refresh_official_quotas_async(&mut self, force_refresh: bool, cx: &mut Context<Self>)
    {
        let Some(client) = self.state.active_client() else {
            return;
        };
        let host_id = self.state.active_host_id.clone();
        self.quota_refresh_seq = self.quota_refresh_seq.wrapping_add(1);
        let req_seq = self.quota_refresh_seq;
        self.state.official_quota.loading = true;
        self.state.official_quota.fetched_host_id = Some(host_id.clone());
        self.state.official_quota.last_fetched_at = Some(Instant::now());
        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::QueryOfficialQuotas { force_refresh }) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.state.active_host_id == host_id && this.quota_refresh_seq == req_seq {
                    this.state.official_quota.loading = false;
                    match res {
                        Ok(RpcResponse::OfficialQuotas(list)) => {
                            this.state.official_quota.quotas = list;
                            this.state.official_quota.last_fetched_at = Some(Instant::now());
                        }
                        _ => {
                            // Allow retry sooner after a transient RPC error instead of waiting a full refresh cycle (`L8`).
                            this.state.official_quota.last_fetched_at = Instant::now().checked_sub(Duration::from_secs(35));
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Compact, cohesive single-row sidebar trigger positioned directly above Settings (`#25`).
    pub(in crate::ui) fn render_sidebar_official_quota(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<Div>
    {
        if !self.has_official_quota_agents() {
            return None;
        }
        let lang = self.state.language;
        let sb = SidebarSurface::resolve(p, self.state.preferences.translucent_sidebar);
        let qstate = &self.state.official_quota;
        let is_open = matches!(self.active_overlay, ActiveOverlay::OfficialQuotaPopover { .. });

        let min_pct = qstate
            .quotas
            .iter()
            .flat_map(|q| q.groups.iter())
            .flat_map(|g| g.buckets.iter())
            .filter_map(|b| b.remaining_percent)
            .min();

        let title = match lang {
            Language::ZhCn => "账号余量",
            Language::English => "Account Quota",
        };

        let right_indicator: AnyElement = if qstate.loading && qstate.quotas.is_empty() {
            lucide(IconName::LoaderCircle, 12., p.text_secondary).into_any_element()
        } else if let Some(pct) = min_pct {
            let col = quota_pct_color(Some(pct), p);
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .h(px(19.))
                        .px_1p5()
                        .rounded_full()
                        .bg(rgba((col << 8) | if p.is_dark { 0x22 } else { 0x16 }))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(col)))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .line_height(px(15.))
                                .mb(px(1.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(col))
                                .child(format!("{pct}%")),
                        ),
                )
                .child(lucide(IconName::ChevronRight, 13., p.text_secondary))
                .into_any_element()
        } else {
            lucide(IconName::ChevronRight, 13., p.text_secondary).into_any_element()
        };

        Some(
            div().child(
                div()
                    .id("btn-official-quota-trigger")
                    .relative()
                    .w_full()
                    .h(px(36.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if is_open { sb.active_border } else { rgba(0x00000000) })
                    .bg(if is_open { sb.active_bg } else { rgba(0x00000000) })
                    .hover(move |s| s.bg(if is_open { sb.active_bg } else { sb.hover_bg }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let opening = !matches!(this.active_overlay, ActiveOverlay::OfficialQuotaPopover { .. });
                        if opening {
                            this.active_overlay = ActiveOverlay::OfficialQuotaPopover {
                                anchor_key: "sidebar-official-quota".into(),
                            };
                            let stale = this.state.official_quota.last_fetched_at.is_none_or(|ts| ts.elapsed() >= QUOTA_OPEN_STALE_AFTER);
                            if (this.state.official_quota.quotas.is_empty() || stale) && !this.state.official_quota.loading {
                                this.refresh_official_quotas_async(true, cx);
                            }
                        } else {
                            this.active_overlay = ActiveOverlay::None;
                        }
                        cx.notify();
                    }))
                    .child(self.anchor_tracker("sidebar-official-quota"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(lucide(IconName::Gauge, 16., p.text_secondary))
                            .child(div().truncate().child(title)),
                    )
                    .child(right_indicator),
            ),
        )
    }
}
