//! Official account quota summary widget rendered above the Settings button in the left sidebar (`#1`).
//!
//! Only visible when at least one enabled agent on the active host uses Official authentication
//! (`ProviderAuthKind::Official`, never third-party API gateways). Queries run asynchronously off
//! the GPUI UI thread so the sidebar never stutters.

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn has_official_quota_agents(&self) -> bool
    {
        self.state.provider_snapshots.iter().any(|snap| {
            self.state.enabled_agents.contains(&snap.agent)
                && snap.detection.installed
                && snap.auth.as_ref().is_some_and(|a| a.kind == ProviderAuthKind::Official)
                && matches!(snap.agent, AgentKind::Codex | AgentKind::Antigravity)
        })
    }

    pub(in crate::ui) fn ensure_official_quotas_loaded(&mut self, cx: &mut Context<Self>)
    {
        if !self.has_official_quota_agents() || self.state.official_quota.loading {
            return;
        }
        let active_host = self.state.active_host_id.clone();
        if self.state.official_quota.fetched_host_id.as_deref() == Some(active_host.as_str()) {
            return;
        }
        self.refresh_official_quotas_async(false, cx);
    }

    pub(in crate::ui) fn refresh_official_quotas_async(&mut self, force_refresh: bool, cx: &mut Context<Self>)
    {
        let Some(client) = self.state.active_client() else {
            return;
        };
        let host_id = self.state.active_host_id.clone();
        self.state.official_quota.loading = true;
        self.state.official_quota.fetched_host_id = Some(host_id.clone());
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let res = client.call(RpcRequest::QueryOfficialQuotas { force_refresh });
            let _ = tx.send(res);
        });
        cx.spawn(async move |weak, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(60)).await;
            match rx.try_recv() {
                Ok(res) => {
                    let _ = weak.update(cx, |this, cx| {
                        if this.state.active_host_id == host_id {
                            this.state.official_quota.loading = false;
                            if let Ok(RpcResponse::OfficialQuotas(list)) = res {
                                this.state.official_quota.quotas = list;
                            }
                            cx.notify();
                        }
                    });
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.state.official_quota.loading = false;
                        cx.notify();
                    });
                    return;
                }
            }
        })
        .detach();
    }

    pub(in crate::ui) fn render_sidebar_official_quota(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<Div>
    {
        if !self.has_official_quota_agents() {
            return None;
        }
        let lang = self.state.language;
        let qstate = &self.state.official_quota;
        let expanded = qstate.expanded;

        let summary_pills: Vec<(String, Option<u8>)> = qstate
            .quotas
            .iter()
            .map(|q| {
                let tag = match q.agent {
                    AgentKind::Codex => "Codex",
                    AgentKind::Antigravity => "Agy",
                    AgentKind::Pi => "Pi",
                };
                let min_pct = q.groups.iter().flat_map(|g| g.buckets.iter()).filter_map(|b| b.remaining_percent).min();
                (tag.to_owned(), min_pct)
            })
            .collect();

        let title = match lang {
            Language::ZhCn => "官方账号余量",
            Language::English => "Account Quota",
        };

        let mut card = div()
            .rounded_lg()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .px_2()
            .py_1p5()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id("btn-toggle-official-quota")
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.official_quota.expanded = !this.state.official_quota.expanded;
                                if this.state.official_quota.quotas.is_empty() && !this.state.official_quota.loading {
                                    this.refresh_official_quotas_async(false, cx);
                                }
                                cx.notify();
                            }))
                            .child(lucide(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }, 12., p.text_secondary))
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(title)),
                    )
                    .child(
                        div()
                            .id("btn-refresh-official-quota")
                            .p_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_official_quotas_async(true, cx);
                                cx.notify();
                            }))
                            .child(lucide(IconName::RefreshCw, 12., p.text_secondary)),
                    ),
            );

        if !expanded {
            if qstate.loading && summary_pills.is_empty() {
                card = card.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                    Language::ZhCn => "正在查询余量…",
                    Language::English => "Checking quota…",
                }));
            } else if !summary_pills.is_empty() {
                let mut row = div().flex().items_center().flex_wrap().gap_1();
                for (tag, pct) in summary_pills {
                    let pct_color = quota_pct_color(pct, p);
                    let label = match pct {
                        Some(v) => format!("{tag} {v}%"),
                        None => format!("{tag} --"),
                    };
                    row = row.child(div().px_1p5().py_0p5().rounded_sm().bg(rgb(p.hover_bg)).text_xs().text_color(rgb(pct_color)).child(label));
                }
                card = card.child(row);
            }
            return Some(card);
        }

        if qstate.loading && qstate.quotas.is_empty() {
            card = card.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "正在查询官方余量…",
                Language::English => "Fetching official quota…",
            }));
            return Some(card);
        }

        for q in &qstate.quotas {
            let mut agent_box = div().pt_1().border_t_1().border_color(rgb(p.border)).flex().flex_col().gap_1();
            let mut hdr = div()
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text_primary))
                .child(q.agent.display_name());
            if let Some(plan) = q.plan_label.as_deref().or(q.credits_summary.as_deref()) {
                hdr = hdr.child(div().text_xs().text_color(rgb(p.text_secondary)).child(plan.to_owned()));
            }
            agent_box = agent_box.child(hdr);

            if let Some(err) = q.error.as_deref() {
                agent_box = agent_box.child(div().text_xs().text_color(rgb(p.status_warn)).child(err.to_owned()));
            } else if q.groups.is_empty() {
                agent_box = agent_box.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                    Language::ZhCn => "暂无余量数据",
                    Language::English => "No quota data",
                }));
            } else {
                for group in &q.groups {
                    if q.groups.len() > 1 {
                        agent_box = agent_box.child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(group.name.clone()));
                    }
                    for b in &group.buckets {
                        let pct = b.remaining_percent.unwrap_or(0);
                        let bar_color = quota_pct_color(b.remaining_percent, p);
                        let reset_str = b.reset_at.as_deref().and_then(|ts| format_reset_remaining(ts, lang));
                        let win_lbl = if b.window.is_empty() { b.label.clone() } else { b.window.clone() };
                        agent_box = agent_box
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(div().text_color(rgb(p.text_secondary)).child(win_lbl))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .when_some(reset_str, |el, r| el.child(div().text_color(rgb(p.text_secondary)).child(r)))
                                            .child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(bar_color)).child(format!("{pct}%"))),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(rgb(p.hover_bg))
                                    .overflow_hidden()
                                    .child(div().h_full().w(relative((f32::from(pct) / 100.0).clamp(0.0, 1.0))).bg(rgb(bar_color))),
                            );
                    }
                }
            }
            card = card.child(agent_box);
        }

        Some(card)
    }
}

fn quota_pct_color(pct: Option<u8>, p: NeutralPalette) -> u32
{
    match pct {
        Some(v) if v <= 15 => p.status_error,
        Some(v) if v <= 35 => p.status_warn,
        Some(_) => p.status_ok,
        None => p.text_secondary,
    }
}

fn format_reset_remaining(rfc3339: &str, lang: Language) -> Option<String>
{
    let target = chrono::DateTime::parse_from_rfc3339(rfc3339).ok()?.with_timezone(&chrono::Utc);
    let secs = (target - chrono::Utc::now()).num_seconds();
    if secs <= 0 {
        return None;
    }
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;
    Some(if days > 0 {
        let rem_h = hours % 24;
        match lang {
            Language::ZhCn => format!("{days}天{rem_h}时后重置"),
            Language::English => format!("{days}d {rem_h}h"),
        }
    } else if hours > 0 {
        let rem_m = mins % 60;
        match lang {
            Language::ZhCn => format!("{hours}时{rem_m}分后重置"),
            Language::English => format!("{hours}h {rem_m}m"),
        }
    } else {
        match lang {
            Language::ZhCn => format!("{mins}分后重置"),
            Language::English => format!("{mins}m"),
        }
    })
}
