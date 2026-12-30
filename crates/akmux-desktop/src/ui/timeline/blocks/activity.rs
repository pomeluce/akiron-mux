//! Collapsible Activity Group and Activity Step renderers (`TL-08`, `D5`, `D11`, `#1` auto-wrap).

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::preferences::ActivityDisplayMode;
use crate::theme::NeutralPalette;
use crate::timeline_model::{wrap_long_unbroken_lines, ActivityStep, ActivityStepKind};
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_activity_group(
        &self,
        group_id: &str,
        summary_label: &str,
        is_running: bool,
        steps: &[ActivityStep],
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let default_expanded = self.state.preferences.activity_display_mode == ActivityDisplayMode::AlwaysExpanded;
        let toggled = self.state.expanded_activity_groups.contains(group_id);
        let expanded = if default_expanded { !toggled } else { toggled };
        let gid = group_id.to_owned();

        let running_dot: Option<AnyElement> = is_running.then(|| {
            let dot = div().w(px(6.)).h(px(6.)).rounded_full().flex_shrink_0().bg(rgb(p.accent_bg));
            if self.state.preferences.effective_reduce_motion() {
                dot.into_any_element()
            } else {
                dot.with_animation(
                    SharedString::from(format!("act-pulse-{group_id}")),
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(|t| 0.5 - 0.5 * (t * std::f32::consts::TAU).cos()),
                    |el, delta| el.opacity(0.35 + 0.65 * delta),
                )
                .into_any_element()
            }
        });

        let mut box_el = div().w_full().min_w_0().flex().flex_col().gap_1p5().child(
            div()
                .id(SharedString::from(format!("act-grp-{group_id}")))
                .w_full()
                .min_w_0()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1p5()
                .py_0p5()
                .text_xs()
                .text_color(if is_running { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                .hover(|s| s.text_color(rgb(p.text_primary)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.toggle_activity_group(&gid);
                    cx.notify();
                }))
                .when_some(running_dot, |el, dot| el.child(dot))
                .child(div().min_w_0().truncate().child(summary_label.to_owned()))
                .child(lucide(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }, 13., p.text_secondary)),
        );

        if expanded {
            let mut steps_col = div().w_full().min_w_0().ml_1p5().pl_3().border_l_1().border_color(rgb(p.border)).flex().flex_col().gap_1();
            for step in steps {
                steps_col = steps_col.child(self.render_activity_step(step, p, cx));
            }
            if self.state.preferences.effective_reduce_motion() {
                box_el = box_el.child(steps_col);
            } else {
                box_el = box_el.child(steps_col.with_animation(
                    SharedString::from(format!("act-open-{group_id}")),
                    Animation::new(Duration::from_millis(135)).with_easing(ease_out_cubic),
                    |el, delta| el.opacity(0.25 + 0.75 * delta).mt(px((1.0 - delta) * -4.0)),
                ));
            }
        }
        box_el.into_any_element()
    }

    pub(in crate::ui) fn render_activity_step(&self, step: &ActivityStep, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let sid = step.id.clone();
        let expanded = self.state.expanded_activity_steps.contains(&sid);
        let approval_icon: Option<(IconName, u32)> = match &step.detail {
            ActivityStepKind::Approval { is_denied, .. } => Some(if *is_denied { (IconName::X, p.status_error) } else { (IconName::Check, p.status_ok) }),
            _ => None,
        };
        let status_dot = if approval_icon.is_some() {
            None
        } else if step.is_running {
            Some(p.status_ok)
        } else if step.is_error {
            Some(p.status_error)
        } else {
            None
        };

        let mut el = div().w_full().min_w_0().flex().flex_col().gap_1().child(
            div()
                .id(SharedString::from(format!("act-step-{sid}")))
                .w_full()
                .min_w_0()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(if step.is_error { rgb(p.status_error) } else { rgb(p.text_secondary) })
                .hover(|s| s.text_color(rgb(p.text_primary)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.toggle_activity_step(&sid);
                    cx.notify();
                }))
                .when_some(approval_icon, |row, (icon, col)| row.child(lucide(icon, 11., col)))
                .when_some(status_dot, |row, col| row.child(div().w(px(5.)).h(px(5.)).rounded_full().flex_shrink_0().bg(rgb(col))))
                .child(div().min_w_0().truncate().child(step.label.clone()))
                .child(lucide(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }, 12., p.text_secondary)),
        );

        if expanded {
            let is_reasoning = matches!(step.detail, ActivityStepKind::Reasoning { .. });
            let mono_font = SharedString::from(self.effective_code_font_family());
            let detail_text = match &step.detail {
                ActivityStepKind::Reasoning { content_markdown, .. } => content_markdown.clone(),
                ActivityStepKind::ToolCall {
                    tool_name,
                    args_pretty,
                    output,
                    duration_ms,
                    ..
                } => {
                    let dur = duration_ms.map(|ms| format!(" ({ms}ms)")).unwrap_or_default();
                    let mut buf = format!("Tool: {tool_name}{dur}");
                    if !args_pretty.is_empty() {
                        buf.push_str(&format!("\nArgs:\n{args_pretty}"));
                    }
                    if !output.is_empty() {
                        let clipped: String = output.chars().take(1800).collect();
                        buf.push_str(&format!("\nOutput:\n{clipped}"));
                    }
                    buf
                }
                ActivityStepKind::SubagentRun { role, status, summary } => {
                    format!("Subagent [{role}] ({status:?})\n{summary}")
                }
                ActivityStepKind::Approval {
                    scope,
                    title,
                    command_or_diff,
                    option_id,
                    ..
                } => {
                    let res_label = crate::timeline_model::localized_approval_resolution_label(option_id, lang);
                    let mut buf = format!("{res_label} ({scope})\n{title}");
                    if !command_or_diff.trim().is_empty() {
                        let clipped: String = command_or_diff.chars().take(1800).collect();
                        buf.push_str(&format!("\n\n{clipped}"));
                    }
                    buf
                }
            };
            let copy_val = detail_text.clone();
            let detail_body: AnyElement = if is_reasoning {
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(self.render_markdown_view(SharedString::from(format!("reason-md-{}", step.id)), detail_text, p, cx))
                    .into_any_element()
            } else {
                // Soft-wrap long unbroken command lines / JSON paths + cap height with vertical scroll (`#1`).
                let wrapped = wrap_long_unbroken_lines(&detail_text, 82);
                div()
                    .id(SharedString::from(format!("step-body-{}", step.id)))
                    .w_full()
                    .min_w_0()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .font_family(mono_font)
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(wrapped)
                    .into_any_element()
            };
            el = el.child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .p_2p5()
                    .rounded_md()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(detail_body)
                    .child(
                        div()
                            .id(SharedString::from(format!("copy-step-{}", step.id)))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .hover(|s| s.text_color(rgb(p.text_primary)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_to_clipboard(copy_val.clone(), copied_msg, cx);
                            }))
                            .child(i18n::text(lang, "timeline.copy")),
                    ),
            );
        }
        el
    }
}
