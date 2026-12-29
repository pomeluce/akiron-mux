//! Scheduled Tasks & Automations dashboard view: search, quick preset pills, task cards, and tabs (`#6`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::draft::format_recurrence_badge;
use super::{schedule_meta_pill, schedule_meta_pill_with_leading};
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::window_chrome::{render_window_controls, uses_custom_window_controls, window_drag_spacer, MACOS_TRAFFIC_LIGHT_INSET_PX};
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_automations_inbox(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.automations_search_input.read(cx).value().trim().to_ascii_lowercase();
        let active_tab = self.automations_tab; // 0 = Tasks, 1 = History

        let filtered_tasks: Vec<&ScheduledTask> = self
            .state
            .scheduled_tasks
            .iter()
            .filter(|t| {
                query.is_empty()
                    || t.title.to_ascii_lowercase().contains(&query)
                    || t.prompt_or_goal.to_ascii_lowercase().contains(&query)
                    || t.agent.display_name().to_ascii_lowercase().contains(&query)
            })
            .collect();

        let filtered_inbox: Vec<&AutomationInboxItem> = self
            .state
            .automation_inbox
            .iter()
            .filter(|it| query.is_empty() || it.title.to_ascii_lowercase().contains(&query) || it.summary.to_ascii_lowercase().contains(&query))
            .collect();

        // Quick preset template pills
        let presets = [
            (0u8, IconName::FileText, i18n::pick(lang, "每日跨 Agent 工作日报", "Daily Cross-Agent Report")),
            (1u8, IconName::Calendar, i18n::pick(lang, "每周项目周报", "Weekly Project Digest")),
            (2u8, IconName::Globe, i18n::pick(lang, "前端页面巡检", "Web UI Health Check")),
        ];
        let mut preset_row = div().flex().flex_wrap().items_center().gap_2();
        for (pid, icon, label) in presets {
            preset_row = preset_row.child(
                div()
                    .id(SharedString::from(format!("sched-preset-{pid}")))
                    .h(px(28.))
                    .px_2p5()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_new_schedule_modal(Some(pid), window, cx);
                    }))
                    .child(lucide(icon, 12., p.text_secondary))
                    .child(label),
            );
        }

        // Tasks Grid / Cards
        let mut tasks_col = div().flex().flex_col().gap_2p5();
        if filtered_tasks.is_empty() {
            tasks_col = tasks_col.child(
                div()
                    .p_8()
                    .rounded_2xl()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(lucide(IconName::Clock, 22., p.text_secondary))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .child(if self.state.scheduled_tasks.is_empty() {
                                i18n::pick(lang, "还没有定时任务", "No scheduled tasks yet")
                            } else {
                                i18n::pick(lang, "未找到匹配的定时任务", "No matching scheduled tasks")
                            }),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(
                        lang,
                        "创建定时任务以自动汇总跨 Agent 会话进展、执行项目检查或页面巡检",
                        "Schedule automated tasks to summarize cross-agent threads, inspect repos, or check web pages",
                    ))),
            );
        } else {
            for (idx, task) in filtered_tasks.into_iter().enumerate() {
                let task_for_edit = task.clone();
                let tid_toggle = task.id.clone();
                let tid_run = task.id.clone();
                let tid_del = task.id.clone();
                let title_del = task.title.clone();
                let enabled = task.enabled;
                let paused_note = task.paused_reason.clone();
                let cadence = format_recurrence_badge(lang, &task.recurrence);
                let (target_agent_icon, target_badge) = match &task.target {
                    ScheduleExecutionTarget::FreshRun { .. } => (None, i18n::pick(lang, "每次新聊天", "New chat").to_owned()),
                    ScheduleExecutionTarget::ThreadBound { thread_id, .. } => {
                        let bound = self.state.threads.iter().find(|t| t.id == *thread_id);
                        let ttitle = bound.map(|t| t.title.clone()).unwrap_or_else(|| thread_id.clone());
                        (bound.map(|t| t.agent).or(Some(task.agent)), format!("{}: {ttitle}", i18n::pick(lang, "关联会话", "Bound")))
                    }
                };
                let model_pill = task.model.as_deref().map(|m| match task.reasoning_effort.as_deref() {
                    Some(eff) if !eff.is_empty() => format!("{m} · {eff}"),
                    _ => m.to_owned(),
                });

                tasks_col = tasks_col.child(
                    div()
                        .p_4()
                        .rounded_2xl()
                        .bg(rgb(p.card_bg))
                        .border_1()
                        .border_color(if paused_note.is_some() { rgb(p.status_warn) } else { rgb(p.border) })
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div().flex().items_center().gap_2().child(agent_icon(task.agent, 15., p)).child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.text_primary))
                                                    .truncate()
                                                    .child(task.title.clone()),
                                            ),
                                        )
                                        .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(task.prompt_or_goal.clone())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .flex_shrink_0()
                                        .child(self.toggle_btn(
                                            SharedString::from(format!("sched-toggle-{idx}")),
                                            enabled,
                                            p,
                                            cx.listener(move |this, _, _, cx| {
                                                let _ = this.state.toggle_scheduled_task(&tid_toggle, !enabled);
                                                cx.notify();
                                            }),
                                        ))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("sched-edit-{idx}")))
                                                .w(px(30.))
                                                .h(px(30.))
                                                .rounded_lg()
                                                .cursor_pointer()
                                                .bg(rgb(p.secondary_btn_bg))
                                                .border_1()
                                                .border_color(rgb(p.secondary_btn_border))
                                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.open_edit_schedule_modal(&task_for_edit, window, cx);
                                                }))
                                                .child(lucide(IconName::Pencil, 13., p.secondary_btn_fg)),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("run-now-{idx}")))
                                                .w(px(30.))
                                                .h(px(30.))
                                                .rounded_lg()
                                                .cursor_pointer()
                                                .bg(rgb(p.secondary_btn_bg))
                                                .border_1()
                                                .border_color(rgb(p.secondary_btn_border))
                                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let _ = this.state.run_scheduled_task_now(&tid_run);
                                                    cx.notify();
                                                }))
                                                .child(lucide(IconName::Play, 13., p.secondary_btn_fg)),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("sched-del-{idx}")))
                                                .w(px(30.))
                                                .h(px(30.))
                                                .rounded_lg()
                                                .cursor_pointer()
                                                .bg(rgb(p.secondary_btn_bg))
                                                .border_1()
                                                .border_color(rgb(p.secondary_btn_border))
                                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_overlay = ActiveOverlay::ConfirmDeleteScheduledTask {
                                                        task_id: tid_del.clone(),
                                                        title: title_del.clone(),
                                                    };
                                                    cx.notify();
                                                }))
                                                .child(lucide(IconName::Trash, 13., p.status_error)),
                                        ),
                                ),
                        )
                        // Metadata pills row
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .child(schedule_meta_pill(IconName::Clock, cadence, p))
                                .child(match target_agent_icon {
                                    Some(ag) => schedule_meta_pill_with_leading(agent_icon(ag, 11., p), target_badge, p),
                                    None => schedule_meta_pill(IconName::MessageSquare, target_badge, p),
                                })
                                .when_some(model_pill, |el, mp| el.child(schedule_meta_pill(IconName::Cpu, mp, p)))
                                .when(task.workspace_inspection.enabled, |el| {
                                    el.child(schedule_meta_pill(IconName::Layers, i18n::pick(lang, "跨 Agent 汇总", "Cross-Agent"), p))
                                })
                                .when(task.enable_browser_mcp, |el| {
                                    el.child(schedule_meta_pill(IconName::Globe, i18n::pick(lang, "浏览器", "Browser"), p))
                                }),
                        )
                        .when_some(paused_note, |el, reason| {
                            el.child(div().text_xs().text_color(rgb(p.status_warn)).child(i18n::format_error_message(&reason, lang)))
                        }),
                );
            }
        }

        let inbox_col = self.render_automation_history_list(filtered_inbox, p, cx);

        let show_win_controls = uses_custom_window_controls(self.state.preferences.window_titlebar_style);
        let auto_pl = if cfg!(target_os = "macos") && self.state.sidebar_collapsed {
            px(MACOS_TRAFFIC_LIGHT_INSET_PX + 8.0)
        } else {
            px(20.)
        };

        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(p.canvas_bg))
            // Header (`#7` custom client titlebar + native controls)
            .child(
                div()
                    .h(px(48.))
                    .pl(auto_pl)
                    .when(!show_win_controls, |el| el.pr_5())
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .when(self.state.sidebar_collapsed, |el| {
                                el.child(
                                    div()
                                        .id("btn-auto-expand-sidebar")
                                        .w(px(28.))
                                        .h(px(28.))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.sidebar_collapsed = false;
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::PanelLeft, 15., p.text_secondary)),
                                )
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::pick(lang, "定时任务", "Scheduled Tasks")),
                            ),
                    )
                    .child(window_drag_spacer("drag-automations-header"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .when(show_win_controls, |el| el.pr_1p5())
                            .child(div().w(px(220.)).child(Input::new(&self.automations_search_input)))
                            .child(
                                div()
                                    .id("btn-new-scheduled-task")
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .bg(rgb(p.primary_btn_bg))
                                    .border_1()
                                    .border_color(rgb(p.border_strong))
                                    .hover(|s| s.bg(rgb(p.primary_btn_hover)))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.primary_btn_fg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_schedule_modal(None, window, cx);
                                    }))
                                    .child(lucide(IconName::Plus, 13., p.primary_btn_fg))
                                    .child(i18n::pick(lang, "添加任务", "Add Task")),
                            )
                            .child(self.secondary_btn(
                                "btn-refresh-automations",
                                i18n::text(lang, "inspector.refresh"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.refresh_automations();
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id("btn-close-automations")
                                    .h_8()
                                    .px_3()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .bg(rgb(p.secondary_btn_bg))
                                    .border_1()
                                    .border_color(rgb(p.secondary_btn_border))
                                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.secondary_btn_fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.return_to_workspace_preserving_scroll(cx);
                                    }))
                                    .child(lucide(IconName::ArrowLeft, 13., p.secondary_btn_fg))
                                    .child(i18n::text(lang, "settings.back")),
                            ),
                    )
                    .when(show_win_controls, |el| el.child(render_window_controls(self.is_window_maximized, p, cx))),
            )
            // Body
            .child(
                div().id("automations-scroll").flex_1().min_h_0().overflow_y_scroll().p_6().child(
                    div()
                        .w_full()
                        .max_w(px(820.))
                        .mx_auto()
                        .flex()
                        .flex_col()
                        .gap_4()
                        // Sub-tabs + Quick Presets
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(self.seg_btn(
                                            "auto-tab-tasks",
                                            &format!("{} ({})", i18n::pick(lang, "全部任务", "Tasks"), self.state.scheduled_tasks.len()),
                                            active_tab == 0,
                                            p,
                                            cx.listener(|t, _, _, cx| {
                                                t.automations_tab = 0;
                                                cx.notify();
                                            }),
                                        ))
                                        .child(self.seg_btn(
                                            "auto-tab-inbox",
                                            &format!("{} ({})", i18n::pick(lang, "运行记录", "Run History"), self.state.automation_inbox.len()),
                                            active_tab == 1,
                                            p,
                                            cx.listener(|t, _, _, cx| {
                                                t.automations_tab = 1;
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .child(preset_row),
                        )
                        .child(if active_tab == 0 { tasks_col.into_any_element() } else { inbox_col.into_any_element() }),
                ),
            )
    }
}
