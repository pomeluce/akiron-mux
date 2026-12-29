//! Scheduled Task editor draft state, recurrence formatters, and Create/Edit modal openers (`#6`).

use akmux_protocol::*;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::ui::{ActiveOverlay, AkironMuxApp};

#[derive(Clone, Debug)]
pub(crate) struct ScheduleEditorDraft
{
    pub editing_id: Option<String>,
    /// `0 = Daily`, `1 = Interval`, `2 = Weekdays (Mon–Fri)`, `3 = Weekly`, `4 = Custom (Cron)`
    pub repeat_kind: u8,
    pub time_hour: u8,
    pub time_minute: u8,
    pub interval_secs: u64,
    pub weekdays: Vec<u8>,
    pub advanced_open: bool,
    pub open_picker: Option<String>,
    pub notification_policy: ScheduleNotificationPolicy,
    pub new_chat_each_run: bool,
    pub bound_thread_id: Option<String>,
    pub rollover_max_turns: u32,
    pub target_project_id: Option<String>,
    pub target_group_id: Option<String>,
    pub use_isolated_worktree: bool,
    pub agent: AgentKind,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub workspace_inspection_enabled: bool,
    pub lookback_hours: u32,
    pub scope_project_id: Option<String>,
    pub scope_group_id: Option<String>,
    pub unattended: UnattendedPolicy,
    pub enable_browser_mcp: bool,
    pub missed_run: MissedRunPolicy,
    pub concurrency: ConcurrencyPolicy,
}

impl Default for ScheduleEditorDraft
{
    fn default() -> Self
    {
        Self {
            editing_id: None,
            repeat_kind: 0,
            time_hour: 18,
            time_minute: 0,
            interval_secs: 3600,
            weekdays: vec![5],
            advanced_open: false,
            open_picker: None,
            notification_policy: ScheduleNotificationPolicy::Important,
            new_chat_each_run: true,
            bound_thread_id: None,
            rollover_max_turns: 0,
            target_project_id: None,
            target_group_id: None,
            use_isolated_worktree: false,
            agent: AgentKind::Codex,
            model: None,
            reasoning_effort: None,
            workspace_inspection_enabled: true,
            lookback_hours: 24,
            scope_project_id: None,
            scope_group_id: None,
            unattended: UnattendedPolicy::ReadOnly,
            enable_browser_mcp: false,
            missed_run: MissedRunPolicy::Skip,
            concurrency: ConcurrencyPolicy::Queue,
        }
    }
}

pub(in crate::ui) fn format_recurrence_badge(lang: Language, rec: &ScheduleRecurrence) -> String
{
    match rec {
        ScheduleRecurrence::Daily { hour, minute } => format!("{} {:02}:{:02}", i18n::pick(lang, "每天", "Daily"), hour, minute),
        ScheduleRecurrence::Weekly { weekdays, hour, minute } => {
            if weekdays.as_slice() == [1, 2, 3, 4, 5] {
                format!("{} {:02}:{:02}", i18n::pick(lang, "工作日", "Weekdays"), hour, minute)
            } else {
                let names = weekdays.iter().map(|&d| weekday_short(lang, d)).collect::<Vec<_>>().join(",");
                format!("{} ({names}) {:02}:{:02}", i18n::pick(lang, "每周", "Weekly"), hour, minute)
            }
        }
        ScheduleRecurrence::Interval { every_seconds } => {
            let mins = every_seconds / 60;
            if mins >= 60 && mins % 60 == 0 {
                format!("{} {}h", i18n::pick(lang, "每", "Every"), mins / 60)
            } else {
                format!("{} {}m", i18n::pick(lang, "每", "Every"), mins.max(1))
            }
        }
        ScheduleRecurrence::Cron { expression } => format!("Cron · {expression}"),
        ScheduleRecurrence::Monthly { day_of_month, hour, minute } => {
            format!("{} {day_of_month} {:02}:{:02}", i18n::pick(lang, "每月", "Monthly"), hour, minute)
        }
        ScheduleRecurrence::OneShot { run_at } => run_at.clone(),
    }
}

pub(in crate::ui) fn weekday_short(lang: Language, d: u8) -> &'static str
{
    match (lang, d) {
        (Language::ZhCn, 1) => "一",
        (Language::ZhCn, 2) => "二",
        (Language::ZhCn, 3) => "三",
        (Language::ZhCn, 4) => "四",
        (Language::ZhCn, 5) => "五",
        (Language::ZhCn, 6) => "六",
        (Language::ZhCn, _) => "日",
        (Language::English, 1) => "Mon",
        (Language::English, 2) => "Tue",
        (Language::English, 3) => "Wed",
        (Language::English, 4) => "Thu",
        (Language::English, 5) => "Fri",
        (Language::English, 6) => "Sat",
        (Language::English, _) => "Sun",
    }
}

pub(in crate::ui) fn local_tz_offset_string() -> String
{
    let secs = chrono::Local::now().offset().local_minus_utc();
    let sign = if secs >= 0 { '+' } else { '-' };
    let abs = secs.unsigned_abs();
    format!("{sign}{:02}:{:02}", abs / 3600, (abs % 3600) / 60)
}

impl AkironMuxApp
{
    pub(in crate::ui) fn open_new_schedule_modal(&mut self, preset: Option<u8>, window: &mut Window, cx: &mut Context<Self>)
    {
        let lang = self.state.language;
        let ws = self.state.host_workspace_settings.clone();
        let agent = self
            .state
            .selected_composer_agent()
            .or_else(|| self.state.enabled_agents.first().copied())
            .unwrap_or(AgentKind::Codex);
        if !self.state.agent_models.contains_key(&agent) {
            let _ = self.state.refresh_agent_models(agent);
        }
        let mut draft = ScheduleEditorDraft {
            agent,
            model: self.state.selected_composer_model(),
            reasoning_effort: self.state.selected_composer_thinking(),
            workspace_inspection_enabled: ws.schedule_default_workspace_mcp,
            unattended: ws.schedule_default_unattended,
            missed_run: ws.schedule_default_missed_run,
            ..Default::default()
        };
        let (title, prompt) = match preset {
            Some(0) => {
                draft.repeat_kind = 2; // Weekdays
                draft.time_hour = 18;
                draft.time_minute = 0;
                draft.workspace_inspection_enabled = true;
                draft.lookback_hours = 24;
                (
                    i18n::pick(lang, "每日跨 Agent 工作日报", "Daily Cross-Agent Work Report"),
                    i18n::pick(
                        lang,
                        "请汇总过去 24 小时所有已启用 Agent 的会话进展、已完成修改与待办事项，输出结构化每日工作总结。",
                        "Summarize progress, key file edits, and open TODOs across all enabled Agent sessions over the last 24 hours.",
                    ),
                )
            }
            Some(1) => {
                draft.repeat_kind = 3; // Weekly Friday
                draft.weekdays = vec![5];
                draft.time_hour = 17;
                draft.time_minute = 30;
                draft.workspace_inspection_enabled = true;
                draft.lookback_hours = 168;
                (
                    i18n::pick(lang, "每周项目进展周报", "Weekly Project Digest"),
                    i18n::pick(
                        lang,
                        "请检索近 7 天内各项目与会话分组的进展及 Git 提交记录，按项目归类输出本周周报和下周风险提示。",
                        "Inspect the last 7 days of threads and Git commits across projects and produce a categorized weekly engineering digest.",
                    ),
                )
            }
            Some(2) => {
                draft.repeat_kind = 1; // Interval 4h
                draft.interval_secs = 14_400;
                draft.enable_browser_mcp = true;
                draft.workspace_inspection_enabled = false;
                (
                    i18n::pick(lang, "定时前端页面健康巡检", "Scheduled Web UI Health Check"),
                    i18n::pick(
                        lang,
                        "请使用内置浏览器打开本地预览页面，检查控制台错误、网络失败请求并截取关键页面状态汇报异常。",
                        "Open the preview URL in the built-in browser, inspect console/network errors, and report any regressions.",
                    ),
                )
            }
            _ => ("", ""),
        };
        self.schedule_ui.draft = draft;
        self.schedule_ui.title_input.update(cx, |i, cx| {
            i.set_value(title, window, cx);
            i.focus(window, cx);
        });
        self.schedule_ui.prompt_input.update(cx, |i, cx| i.set_value(prompt, window, cx));
        self.schedule_ui.cron_input.update(cx, |i, cx| i.set_value("0 18 * * 1-5", window, cx));
        self.active_overlay = ActiveOverlay::ThreadScheduleModal;
        cx.notify();
    }

    pub(in crate::ui) fn open_edit_schedule_modal(&mut self, task: &ScheduledTask, window: &mut Window, cx: &mut Context<Self>)
    {
        if !self.state.agent_models.contains_key(&task.agent) {
            let _ = self.state.refresh_agent_models(task.agent);
        }
        let mut draft = ScheduleEditorDraft {
            editing_id: Some(task.id.clone()),
            agent: task.agent,
            model: task.model.clone(),
            reasoning_effort: task.reasoning_effort.clone(),
            notification_policy: task.notification_policy,
            workspace_inspection_enabled: task.workspace_inspection.enabled,
            lookback_hours: task.workspace_inspection.lookback_hours,
            scope_project_id: task.workspace_inspection.project_ids.first().cloned(),
            scope_group_id: task.workspace_inspection.group_ids.first().cloned(),
            unattended: task.unattended,
            enable_browser_mcp: task.enable_browser_mcp,
            missed_run: task.missed_run,
            concurrency: task.concurrency,
            ..Default::default()
        };
        let mut cron_str = "0 18 * * 1-5".to_owned();
        match &task.recurrence {
            ScheduleRecurrence::Daily { hour, minute } => {
                draft.repeat_kind = 0;
                draft.time_hour = *hour;
                draft.time_minute = (*minute / 15) * 15;
            }
            ScheduleRecurrence::Interval { every_seconds } => {
                draft.repeat_kind = 1;
                draft.interval_secs = *every_seconds;
            }
            ScheduleRecurrence::Weekly { weekdays, hour, minute } => {
                draft.time_hour = *hour;
                draft.time_minute = (*minute / 15) * 15;
                if weekdays.as_slice() == [1, 2, 3, 4, 5] {
                    draft.repeat_kind = 2;
                } else {
                    draft.repeat_kind = 3;
                    draft.weekdays = weekdays.clone();
                }
            }
            ScheduleRecurrence::Cron { expression } => {
                draft.repeat_kind = 4;
                cron_str = expression.clone();
            }
            _ => {}
        }
        match &task.target {
            ScheduleExecutionTarget::FreshRun {
                project_id,
                group_id,
                use_isolated_worktree,
            } => {
                draft.new_chat_each_run = true;
                draft.target_project_id = project_id.clone();
                draft.target_group_id = group_id.clone();
                draft.use_isolated_worktree = *use_isolated_worktree;
            }
            ScheduleExecutionTarget::ThreadBound { thread_id, rollover } => {
                draft.new_chat_each_run = false;
                draft.bound_thread_id = Some(thread_id.clone());
                draft.rollover_max_turns = match rollover {
                    ContextRolloverPolicy::KeepContinuous => 0,
                    ContextRolloverPolicy::PeriodicRollover { max_turns } => *max_turns,
                };
            }
        }
        self.schedule_ui.draft = draft;
        self.schedule_ui.title_input.update(cx, |i, cx| {
            i.set_value(task.title.clone(), window, cx);
            i.focus(window, cx);
        });
        self.schedule_ui.prompt_input.update(cx, |i, cx| i.set_value(task.prompt_or_goal.clone(), window, cx));
        self.schedule_ui.cron_input.update(cx, |i, cx| i.set_value(cron_str, window, cx));
        self.active_overlay = ActiveOverlay::ThreadScheduleModal;
        cx.notify();
    }

    pub(in crate::ui) fn open_thread_schedule_modal(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let lang = self.state.language;
        let ws = self.state.host_workspace_settings.clone();
        let (active_agent, active_model, active_effort, active_id) = match self.state.active_thread.as_ref() {
            Some(t) => (Some(t.summary.agent), t.model.clone(), t.reasoning_effort.clone(), Some(t.summary.id.clone())),
            None => (None, None, None, None),
        };
        let agent = active_agent
            .or_else(|| self.state.selected_composer_agent())
            .or_else(|| self.state.enabled_agents.first().copied())
            .unwrap_or(AgentKind::Codex);
        if !self.state.agent_models.contains_key(&agent) {
            let _ = self.state.refresh_agent_models(agent);
        }
        self.schedule_ui.draft = ScheduleEditorDraft {
            agent,
            model: active_model.or_else(|| self.state.selected_composer_model()),
            reasoning_effort: active_effort.or_else(|| self.state.selected_composer_thinking()),
            new_chat_each_run: active_id.is_none(),
            bound_thread_id: active_id,
            workspace_inspection_enabled: ws.schedule_default_workspace_mcp,
            unattended: ws.schedule_default_unattended,
            missed_run: ws.schedule_default_missed_run,
            ..Default::default()
        };
        let (def_title, def_prompt) = match lang {
            crate::i18n::Language::ZhCn => ("每日会话总结", "请检索最近所有已启用 Agent 的会话进展，并结合本对话补充内容输出结构化总结。"),
            crate::i18n::Language::English => (
                "Daily Thread Summary",
                "Review recent agent threads and combine with notes in this conversation to produce a structured summary.",
            ),
        };
        self.schedule_ui.title_input.update(cx, |i, cx| {
            i.set_value(def_title, window, cx);
            i.focus(window, cx);
        });
        self.schedule_ui.prompt_input.update(cx, |i, cx| i.set_value(def_prompt, window, cx));
        self.schedule_ui.cron_input.update(cx, |i, cx| i.set_value("0 18 * * 1-5", window, cx));
        self.active_overlay = ActiveOverlay::ThreadScheduleModal;
        cx.notify();
    }
}
