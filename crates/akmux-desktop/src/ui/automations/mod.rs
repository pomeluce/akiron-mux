//! ChatGPT-style Scheduled Tasks & Automations Center with AkironMux Enhancements (`#6`).
//!
//! Cohesive module owning:
//! - `ScheduleEditorDraft`: complete form state for Create / Edit / Thread-attach modal (`draft.rs`)
//! - Scheduled Tasks dashboard: live search, Tasks / Run History tabs, quick preset templates, task cards (`dashboard.rs`)
//! - Create / Edit modal & advanced options (`modal.rs`, `modal_advanced.rs`).

mod dashboard;
mod draft;
mod modal;
mod modal_advanced;
mod modal_options;
mod thread_picker;

pub(crate) use draft::ScheduleEditorDraft;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use self::draft::local_tz_offset_string;
use crate::i18n;
use crate::state::{ShellMode, ToastLevel};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_automation_history_list(&self, filtered_inbox: Vec<&AutomationInboxItem>, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let mut inbox_col = div().flex().flex_col().gap_2();
        if filtered_inbox.is_empty() {
            inbox_col = inbox_col.child(
                div()
                    .p_6()
                    .rounded_2xl()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_center()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(i18n::pick(lang, "暂无定时任务运行记录", "No scheduled run history yet")),
            );
        } else {
            for item in filtered_inbox {
                let item_id = item.id.clone();
                let linked_tid = item.thread_id.clone();
                inbox_col = inbox_col.child(
                    div()
                        .p_3p5()
                        .rounded_xl()
                        .bg(rgb(p.card_bg))
                        .border_1()
                        .border_color(if item.needs_attention { rgb(p.status_warn) } else { rgb(p.border) })
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(format!(
                                    "[{}] {} · {}",
                                    i18n::inbox_kind_label(lang, item.kind),
                                    item.title,
                                    i18n::schedule_status_label(lang, item.status)
                                )))
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(item.summary.clone())),
                        )
                        .when(linked_tid.is_some(), |el| {
                            el.child(self.secondary_btn(
                                SharedString::from(format!("inbox-open-{item_id}")),
                                i18n::pick(lang, "查看对话", "Open chat"),
                                p,
                                cx.listener(move |this, _, window, cx| {
                                    if let Some(tid) = &linked_tid {
                                        this.switch_to_thread(tid, window, cx);
                                    }
                                    this.state.shell_mode = ShellMode::Workspace;
                                    cx.notify();
                                }),
                            ))
                        }),
                );
            }
        }
        inbox_col
    }

    pub(in crate::ui) fn apply_schedule_select_value(&mut self, key: &str, val: &str)
    {
        match key {
            "repeat" => {
                if let Ok(k) = val.parse::<u8>() {
                    self.schedule_ui.draft.repeat_kind = k;
                }
            }
            "time" => {
                if let Some((h, m)) = val.split_once(':') {
                    if let (Ok(hh), Ok(mm)) = (h.parse::<u8>(), m.parse::<u8>()) {
                        self.schedule_ui.draft.time_hour = hh.min(23);
                        self.schedule_ui.draft.time_minute = mm.min(59);
                    }
                }
            }
            "interval" => {
                if let Ok(secs) = val.parse::<u64>() {
                    self.schedule_ui.draft.interval_secs = secs;
                }
            }
            "notify" => {
                self.schedule_ui.draft.notification_policy = match val {
                    "failures" => ScheduleNotificationPolicy::FailuresOnly,
                    "silent" => ScheduleNotificationPolicy::Silent,
                    _ => ScheduleNotificationPolicy::Important,
                };
            }
            "agent" => {
                let ag = match val {
                    "antigravity" => AgentKind::Antigravity,
                    "pi" => AgentKind::Pi,
                    _ => AgentKind::Codex,
                };
                self.schedule_ui.draft.agent = ag;
                if !self.state.agent_models.contains_key(&ag) {
                    let _ = self.state.refresh_agent_models(ag);
                }
                let def = self
                    .state
                    .agent_models
                    .get(&ag)
                    .and_then(|list| list.iter().find(|m| m.is_default).or_else(|| list.first()));
                self.schedule_ui.draft.model = def.map(|m| m.id.clone());
                self.schedule_ui.draft.reasoning_effort = def.and_then(|m| m.default_thinking.clone());
            }
            "model" => {
                if val.is_empty() {
                    self.schedule_ui.draft.model = None;
                    self.schedule_ui.draft.reasoning_effort = None;
                } else {
                    let def_t = self
                        .state
                        .agent_models
                        .get(&self.schedule_ui.draft.agent)
                        .and_then(|list| list.iter().find(|m| m.id == val))
                        .and_then(|m| m.default_thinking.clone());
                    self.schedule_ui.draft.model = Some(val.to_owned());
                    self.schedule_ui.draft.reasoning_effort = def_t;
                }
            }
            "effort" => {
                self.schedule_ui.draft.reasoning_effort = (!val.is_empty()).then(|| val.to_owned());
            }
            "bound_thread" => {
                self.schedule_ui.draft.bound_thread_id = Some(val.to_owned());
                if let Some(t) = self.state.threads.iter().find(|t| t.id == val) {
                    self.schedule_ui.draft.agent = t.agent;
                }
            }
            "target_space" => {
                if let Some(gid) = val.strip_prefix("g:") {
                    self.schedule_ui.draft.target_project_id = None;
                    self.schedule_ui.draft.target_group_id = Some(gid.to_owned());
                } else if let Some(pid) = val.strip_prefix("p:") {
                    self.schedule_ui.draft.target_group_id = None;
                    self.schedule_ui.draft.target_project_id = Some(pid.to_owned());
                } else {
                    self.schedule_ui.draft.target_project_id = None;
                    self.schedule_ui.draft.target_group_id = None;
                }
            }
            "rollover" => {
                self.schedule_ui.draft.rollover_max_turns = val.parse().unwrap_or(0);
            }
            "lookback" => {
                self.schedule_ui.draft.lookback_hours = val.parse().unwrap_or(24);
            }
            "scope" => {
                if let Some(pid) = val.strip_prefix("p:") {
                    self.schedule_ui.draft.scope_project_id = Some(pid.to_owned());
                    self.schedule_ui.draft.scope_group_id = None;
                } else if let Some(gid) = val.strip_prefix("g:") {
                    self.schedule_ui.draft.scope_group_id = Some(gid.to_owned());
                    self.schedule_ui.draft.scope_project_id = None;
                } else {
                    self.schedule_ui.draft.scope_project_id = None;
                    self.schedule_ui.draft.scope_group_id = None;
                }
            }
            "unattended" => {
                self.schedule_ui.draft.unattended = match val {
                    "wt" => UnattendedPolicy::WorktreeSandbox,
                    "ap" => UnattendedPolicy::PauseOnApproval,
                    _ => UnattendedPolicy::ReadOnly,
                };
            }
            "missed" => {
                self.schedule_ui.draft.missed_run = if val == "wake" { MissedRunPolicy::RunOnceOnWake } else { MissedRunPolicy::Skip };
            }
            "conc" => {
                self.schedule_ui.draft.concurrency = if val == "skip" { ConcurrencyPolicy::Skip } else { ConcurrencyPolicy::Queue };
            }
            _ => {}
        }
    }

    pub(in crate::ui) fn submit_schedule_modal(&mut self, cx: &mut Context<Self>)
    {
        let title_raw = self.schedule_ui.title_input.read(cx).value().trim().to_owned();
        let prompt = self.schedule_ui.prompt_input.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            self.state.push_toast(
                ToastLevel::Warning,
                i18n::pick(self.state.language, "请输入定时任务内容或提示词。", "Please enter task instructions."),
            );
            cx.notify();
            return;
        }
        let title = if title_raw.is_empty() {
            prompt.lines().next().unwrap_or("Scheduled Task").chars().take(40).collect()
        } else {
            title_raw
        };
        let d = self.schedule_ui.draft.clone();
        let recurrence = match d.repeat_kind {
            1 => ScheduleRecurrence::Interval {
                every_seconds: d.interval_secs.max(60),
            },
            2 => ScheduleRecurrence::Weekly {
                weekdays: vec![1, 2, 3, 4, 5],
                hour: d.time_hour,
                minute: d.time_minute,
            },
            3 => ScheduleRecurrence::Weekly {
                weekdays: if d.weekdays.is_empty() { vec![5] } else { d.weekdays },
                hour: d.time_hour,
                minute: d.time_minute,
            },
            4 => ScheduleRecurrence::Cron {
                expression: self.schedule_ui.cron_input.read(cx).value().trim().to_owned(),
            },
            _ => ScheduleRecurrence::Daily {
                hour: d.time_hour,
                minute: d.time_minute,
            },
        };
        let target = if d.new_chat_each_run {
            ScheduleExecutionTarget::FreshRun {
                project_id: d.target_project_id,
                group_id: d.target_group_id,
                use_isolated_worktree: d.use_isolated_worktree,
            }
        } else if let Some(tid) = d.bound_thread_id {
            ScheduleExecutionTarget::ThreadBound {
                thread_id: tid,
                rollover: if d.rollover_max_turns > 0 {
                    ContextRolloverPolicy::PeriodicRollover { max_turns: d.rollover_max_turns }
                } else {
                    ContextRolloverPolicy::KeepContinuous
                },
            }
        } else {
            ScheduleExecutionTarget::FreshRun {
                project_id: None,
                group_id: None,
                use_isolated_worktree: false,
            }
        };

        let now = chrono::Utc::now().to_rfc3339();
        let existing_created = d
            .editing_id
            .as_deref()
            .and_then(|id| self.state.scheduled_tasks.iter().find(|t| t.id == id))
            .map(|t| t.created_at.clone());
        let id = d.editing_id.unwrap_or_else(|| format!("sched-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));

        let task = ScheduledTask {
            id,
            title,
            prompt_or_goal: prompt,
            agent: d.agent,
            model: d.model,
            reasoning_effort: d.reasoning_effort,
            recurrence,
            repeat_enabled: true,
            timezone: local_tz_offset_string(),
            start_at: None,
            end_at: None,
            enabled: true,
            paused_reason: None,
            target,
            concurrency: d.concurrency,
            missed_run: d.missed_run,
            unattended: d.unattended,
            notification_policy: d.notification_policy,
            max_duration_secs: 600,
            workspace_inspection: WorkspaceInspectionScope {
                enabled: d.workspace_inspection_enabled,
                lookback_hours: d.lookback_hours,
                project_ids: d.scope_project_id.into_iter().collect(),
                group_ids: d.scope_group_id.into_iter().collect(),
            },
            enable_browser_mcp: d.enable_browser_mcp,
            next_run_at: None,
            last_run_at: None,
            created_at: existing_created.unwrap_or_else(|| now.clone()),
            updated_at: now,
        };
        if self.state.save_scheduled_task(task).is_ok() {
            let msg = i18n::text(self.state.language, "toast.schedule_saved").to_owned();
            self.state.push_toast(ToastLevel::Success, msg);
            self.active_overlay = ActiveOverlay::None;
        }
        cx.notify();
    }
}

pub(in crate::ui) fn schedule_meta_pill(icon: IconName, label: impl Into<String>, p: NeutralPalette) -> Div
{
    schedule_meta_pill_with_leading(lucide(icon, 11., p.text_secondary), label, p)
}

pub(in crate::ui) fn schedule_meta_pill_with_leading(leading: AnyElement, label: impl Into<String>, p: NeutralPalette) -> Div
{
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(rgb(p.sidebar_bg))
        .border_1()
        .border_color(rgb(p.border))
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(11.))
        .text_color(rgb(p.text_secondary))
        .child(leading)
        .child(label.into())
}
