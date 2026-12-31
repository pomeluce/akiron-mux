//! Official account quota Agent-tabbed popover, localization helpers, and tests (`#25`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::quota::quota_pct_color;
use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Agent-tabbed quota inspection popover anchored cleanly above the sidebar trigger (`#25`).
    pub(in crate::ui) fn overlay_official_quota_popover(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let qstate = &self.state.official_quota;
        let mut agents = self.official_quota_agents();
        for q in &qstate.quotas {
            if !agents.contains(&q.agent) {
                agents.push(q.agent);
            }
        }
        let selected_agent = qstate
            .selected_agent
            .filter(|a| agents.contains(a))
            .or_else(|| agents.first().copied())
            .unwrap_or(AgentKind::Codex);

        let title = match lang {
            Language::ZhCn => "官方账号余量",
            Language::English => "Account Quota",
        };

        let header = div()
            .px_1p5()
            .pb_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(lucide(IconName::Gauge, 14., p.text_secondary))
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(title)),
            )
            .child(
                div()
                    .id("btn-refresh-official-quota")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh_official_quotas_async(true, cx);
                        cx.notify();
                    }))
                    .child(lucide(IconName::RefreshCw, 12., p.text_secondary))
                    .child(match lang {
                        Language::ZhCn => "刷新",
                        Language::English => "Refresh",
                    }),
            );

        let mut tabs = div()
            .w_full()
            .p_1()
            .rounded_lg()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap_1();
        for agent in &agents {
            let ag = *agent;
            let active = ag == selected_agent;
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("quota-tab-{}", ag.key())))
                    .flex_1()
                    .h(px(28.))
                    .px_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if active { rgb(p.card_bg) } else { rgba(0x00000000) })
                    .border_1()
                    .border_color(if active { rgb(p.border_strong) } else { rgba(0x00000000) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.official_quota.selected_agent = Some(ag);
                        cx.notify();
                    }))
                    .child(agent_icon(ag, 13., p))
                    .child(ag.display_name()),
            );
        }

        let selected_dto = qstate.quotas.iter().find(|q| q.agent == selected_agent);
        let mut body = div().pt_2p5().px_1().flex().flex_col().gap_2p5();

        if qstate.loading && selected_dto.is_none() {
            body = body.child(
                div()
                    .py_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(lucide(IconName::LoaderCircle, 13., p.text_secondary))
                    .child(match lang {
                        Language::ZhCn => "正在查询官方余量…",
                        Language::English => "Fetching official quota…",
                    }),
            );
        } else if let Some(q) = selected_dto {
            if let Some(plan) = q.plan_label.as_deref().or(q.credits_summary.as_deref()) {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .child(div().text_color(rgb(p.text_secondary)).child(match lang {
                            Language::ZhCn => "订阅方案",
                            Language::English => "Plan",
                        }))
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(rgb(p.hover_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_primary))
                                .child(plan.to_owned()),
                        ),
                );
            }
            if let Some(err) = q.error.as_deref() {
                let err_col = if crate::timeline_model::is_quota_or_rate_limit_text(err) {
                    p.status_error
                } else {
                    p.status_warn
                };
                body = body.child(
                    div()
                        .p_2p5()
                        .rounded_lg()
                        .bg(rgba((err_col << 8) | if p.is_dark { 0x1E } else { 0x12 }))
                        .border_1()
                        .border_color(rgba((err_col << 8) | 0x44))
                        .text_xs()
                        .text_color(rgb(err_col))
                        .child(err.to_owned()),
                );
            } else if q.groups.is_empty() {
                body = body.child(div().py_3().text_center().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                    Language::ZhCn => "暂无余量数据",
                    Language::English => "No quota data available",
                }));
            } else {
                for (g_idx, group) in q.groups.iter().enumerate() {
                    let mut group_el = div().when(g_idx > 0, |el| el.pt_2().border_t_1().border_color(rgb(p.border))).flex().flex_col().gap_2();
                    if q.groups.len() > 1 {
                        let localized_name = localize_quota_group_name(q.agent, &group.name, lang);
                        group_el = group_el.child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text_secondary))
                                .child(localized_name),
                        );
                    }
                    for b in &group.buckets {
                        let pct = b.remaining_percent.unwrap_or(0);
                        let bar_color = quota_pct_color(b.remaining_percent, p);
                        let reset_str = b.reset_at.as_deref().and_then(|ts| format_reset_remaining(ts, lang));
                        let win_lbl = localize_quota_window_label(if b.window.is_empty() { &b.label } else { &b.window }, lang);
                        group_el = group_el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(win_lbl))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .when_some(reset_str, |el, r| el.child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(r)))
                                                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(bar_color)).child(format!("{pct}%"))),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(6.))
                                        .rounded_full()
                                        .bg(rgb(p.hover_bg))
                                        .overflow_hidden()
                                        .child(div().h_full().rounded_full().w(relative((f32::from(pct) / 100.0).clamp(0.0, 1.0))).bg(rgb(bar_color))),
                                ),
                        );
                    }
                    body = body.child(group_el);
                }
            }
        } else {
            body = body.child(div().py_3().text_center().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "点击右上角刷新获取余量信息",
                Language::English => "Click Refresh to fetch quota details",
            }));
        }

        self.popover_card(328., p).p_3().child(header).when(!agents.is_empty(), |el| el.child(tabs)).child(body)
    }
}

/// Localizes official quota sub-group labels so Antigravity buckets render cleanly without exposing
/// standalone third-party brand labels like "Claude" (`#25`).
pub(crate) fn localize_quota_group_name(agent: AgentKind, raw_name: &str, lang: Language) -> String
{
    let lower = raw_name.trim().to_ascii_lowercase();
    if agent == AgentKind::Antigravity {
        if lower.contains("gemini") {
            return match lang {
                Language::ZhCn => "Gemini 模型".into(),
                Language::English => "Gemini Models".into(),
            };
        }
        if lower.contains("claude") || lower.contains("gpt") || lower.contains("third") || lower.contains("partner") {
            return match lang {
                Language::ZhCn => "第三方模型".into(),
                Language::English => "Third-Party Models".into(),
            };
        }
    }
    raw_name.trim().to_owned()
}

fn localize_quota_window_label(raw: &str, lang: Language) -> String
{
    let trimmed = raw.trim();
    match (trimmed.to_ascii_lowercase().as_str(), lang) {
        ("5h" | "5 hour" | "5-hour" | "5 hours", Language::ZhCn) => "5 小时窗口".into(),
        ("5h" | "5 hour" | "5-hour" | "5 hours", Language::English) => "5-Hour Window".into(),
        ("weekly" | "7d" | "week" | "1w", Language::ZhCn) => "每周窗口".into(),
        ("weekly" | "7d" | "week" | "1w", Language::English) => "Weekly Window".into(),
        ("daily" | "24h" | "1d", Language::ZhCn) => "每日窗口".into(),
        ("daily" | "24h" | "1d", Language::English) => "Daily Window".into(),
        _ => trimmed.to_owned(),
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
            Language::English => format!("Resets in {days}d {rem_h}h"),
        }
    } else if hours > 0 {
        let rem_m = mins % 60;
        match lang {
            Language::ZhCn => format!("{hours}时{rem_m}分后重置"),
            Language::English => format!("Resets in {hours}h {rem_m}m"),
        }
    } else {
        match lang {
            Language::ZhCn => format!("{mins}分后重置"),
            Language::English => format!("Resets in {mins}m"),
        }
    })
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::AgentKind;

    use super::localize_quota_group_name;
    use crate::i18n::Language;

    #[test]
    fn antigravity_quota_groups_localize_without_claude_label()
    {
        assert_eq!(localize_quota_group_name(AgentKind::Antigravity, "Gemini Models", Language::ZhCn), "Gemini 模型");
        assert_eq!(localize_quota_group_name(AgentKind::Antigravity, "Gemini Models", Language::English), "Gemini Models");
        let third_zh = localize_quota_group_name(AgentKind::Antigravity, "Claude and GPT models", Language::ZhCn);
        let third_en = localize_quota_group_name(AgentKind::Antigravity, "Claude and GPT models", Language::English);
        assert_eq!(third_zh, "第三方模型");
        assert_eq!(third_en, "Third-Party Models");
        assert!(!third_zh.to_ascii_lowercase().contains("claude"));
        assert!(!third_en.to_ascii_lowercase().contains("claude"));
    }
}
