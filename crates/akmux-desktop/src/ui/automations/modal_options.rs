//! Floating dropdown option resolver for Create / Edit Scheduled Task Modal (`#8`, v3.7).

use akmux_protocol::*;

use crate::i18n;
use crate::ui::AkironMuxApp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::automations) struct ScheduleDropdownOption
{
    pub value: String,
    pub label: String,
    pub agent_icon: Option<AgentKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::automations) struct ScheduleDropdownData
{
    pub current_value: String,
    pub current_label: String,
    pub current_agent_icon: Option<AgentKind>,
    pub options: Vec<ScheduleDropdownOption>,
}

fn text_opt(value: impl Into<String>, label: impl Into<String>) -> ScheduleDropdownOption
{
    ScheduleDropdownOption {
        value: value.into(),
        label: label.into(),
        agent_icon: None,
    }
}

impl AkironMuxApp
{
    /// Resolves typed dropdown state `(current_value, current_label, current_agent_icon, options)`
    /// for any floating dropdown key in the Scheduled Task modal.
    pub(in crate::ui::automations) fn schedule_dropdown_options(&self, key: &str) -> ScheduleDropdownData
    {
        let lang = self.state.language;
        let d = &self.schedule_ui.draft;
        match key {
            "repeat" => {
                let (cur_val, cur) = match d.repeat_kind {
                    0 => ("0", i18n::pick(lang, "每天", "Daily")),
                    1 => ("1", i18n::pick(lang, "运行频率", "Interval")),
                    2 => ("2", i18n::pick(lang, "工作日", "Weekdays")),
                    3 => ("3", i18n::pick(lang, "每周", "Weekly")),
                    _ => ("4", i18n::pick(lang, "自定义", "Custom (Cron)")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("0", i18n::pick(lang, "每天", "Daily")),
                        text_opt("1", i18n::pick(lang, "运行频率", "Interval")),
                        text_opt("2", i18n::pick(lang, "工作日", "Weekdays")),
                        text_opt("3", i18n::pick(lang, "每周", "Weekly")),
                        text_opt("4", i18n::pick(lang, "自定义", "Custom (Cron)")),
                    ],
                }
            }
            "time" => {
                let cur = format!("{:02}:{:02}", d.time_hour, d.time_minute);
                let mut opts = Vec::with_capacity(96);
                for h in 0..24u8 {
                    for m in [0u8, 15, 30, 45] {
                        let s = format!("{h:02}:{m:02}");
                        opts.push(text_opt(s.clone(), s));
                    }
                }
                ScheduleDropdownData {
                    current_value: cur.clone(),
                    current_label: cur,
                    current_agent_icon: None,
                    options: opts,
                }
            }
            "interval" => {
                let (cur_val, cur) = match d.interval_secs {
                    900 => ("900", i18n::pick(lang, "每 15 分钟", "Every 15 min")),
                    1800 => ("1800", i18n::pick(lang, "每 30 分钟", "Every 30 min")),
                    3600 => ("3600", i18n::pick(lang, "每 1 小时", "Every 1 hour")),
                    14_400 => ("14400", i18n::pick(lang, "每 4 小时", "Every 4 hours")),
                    43_200 => ("43200", i18n::pick(lang, "每 12 小时", "Every 12 hours")),
                    other if other < 3600 => ("1800", i18n::pick(lang, "每 30 分钟", "Every 30 min")),
                    _ => ("3600", i18n::pick(lang, "每 1 小时", "Every 1 hour")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("900", i18n::pick(lang, "每 15 分钟", "Every 15 min")),
                        text_opt("1800", i18n::pick(lang, "每 30 分钟", "Every 30 min")),
                        text_opt("3600", i18n::pick(lang, "每 1 小时", "Every 1 hour")),
                        text_opt("14400", i18n::pick(lang, "每 4 小时", "Every 4 hours")),
                        text_opt("43200", i18n::pick(lang, "每 12 小时", "Every 12 hours")),
                    ],
                }
            }
            "notify" => {
                let (cur_val, cur) = match d.notification_policy {
                    ScheduleNotificationPolicy::Important => ("important", i18n::pick(lang, "重要通知", "Important notifications")),
                    ScheduleNotificationPolicy::FailuresOnly => ("failures", i18n::pick(lang, "仅限未成功运行", "Only failed runs")),
                    ScheduleNotificationPolicy::Silent => ("silent", i18n::pick(lang, "静默（仅记录）", "Silent (log only)")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("important", i18n::pick(lang, "重要通知", "Important notifications")),
                        text_opt("failures", i18n::pick(lang, "仅限未成功运行", "Only failed runs")),
                        text_opt("silent", i18n::pick(lang, "静默（仅记录）", "Silent (log only)")),
                    ],
                }
            }
            "agent" => {
                let opts = self
                    .state
                    .enabled_agents
                    .iter()
                    .map(|&ag| ScheduleDropdownOption {
                        value: ag.key().into(),
                        label: ag.display_name().into(),
                        agent_icon: Some(ag),
                    })
                    .collect();
                ScheduleDropdownData {
                    current_value: d.agent.key().into(),
                    current_label: d.agent.display_name().into(),
                    current_agent_icon: Some(d.agent),
                    options: opts,
                }
            }
            "model" => {
                let cur_val = d.model.clone().unwrap_or_default();
                let cur = d.model.clone().unwrap_or_else(|| i18n::pick(lang, "默认模型", "Default model").to_owned());
                let mut opts = vec![text_opt("", i18n::pick(lang, "默认模型", "Default model"))];
                if let Some(models) = self.state.agent_models.get(&d.agent) {
                    for m in models {
                        opts.push(text_opt(m.id.clone(), m.id.clone()));
                    }
                }
                ScheduleDropdownData {
                    current_value: cur_val,
                    current_label: cur,
                    current_agent_icon: None,
                    options: opts,
                }
            }
            "effort" => {
                let cur_val = d.reasoning_effort.clone().unwrap_or_default();
                let cur = d.reasoning_effort.clone().unwrap_or_else(|| i18n::pick(lang, "默认强度", "Default effort").to_owned());
                let supported: Vec<String> = self
                    .state
                    .agent_models
                    .get(&d.agent)
                    .and_then(|list| d.model.as_deref().and_then(|mid| list.iter().find(|m| m.id == mid)))
                    .map(|m| m.supported_thinking_levels.clone())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()]);
                let mut opts = vec![text_opt("", i18n::pick(lang, "默认强度", "Default effort"))];
                for lv in supported {
                    opts.push(text_opt(lv.clone(), lv));
                }
                ScheduleDropdownData {
                    current_value: cur_val,
                    current_label: cur,
                    current_agent_icon: None,
                    options: opts,
                }
            }
            "bound_thread" => {
                let selected = d.bound_thread_id.as_deref().and_then(|tid| self.state.threads.iter().find(|t| t.id == tid));
                let cur_val = selected.map(|t| t.id.clone()).unwrap_or_default();
                let cur = selected
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| i18n::pick(lang, "选择要关联的会话…", "Select target thread…").to_owned());
                ScheduleDropdownData {
                    current_value: cur_val,
                    current_label: cur,
                    current_agent_icon: selected.map(|t| t.agent),
                    options: Vec::new(),
                }
            }
            "target_space" => {
                let (cur_val, cur) = if let Some(pid) = d.target_project_id.as_deref() {
                    self.state
                        .projects
                        .iter()
                        .find(|pr| pr.id == pid)
                        .map(|pr| {
                            (
                                format!("p:{pid}"),
                                format!("{} · {}", i18n::pick(lang, "项目", "Project"), pr.alias.as_deref().unwrap_or(&pr.name)),
                            )
                        })
                        .unwrap_or_else(|| (String::new(), i18n::pick(lang, "会话分区（默认）", "Chat Space (Default)").to_owned()))
                } else if let Some(gid) = d.target_group_id.as_deref() {
                    self.state
                        .session_groups
                        .iter()
                        .find(|g| g.id == gid)
                        .map(|g| (format!("g:{gid}"), format!("{} · {}", i18n::pick(lang, "分组", "Group"), g.name)))
                        .unwrap_or_else(|| (String::new(), i18n::pick(lang, "会话分区（默认）", "Chat Space (Default)").to_owned()))
                } else {
                    (String::new(), i18n::pick(lang, "会话分区（默认）", "Chat Space (Default)").to_owned())
                };
                let mut opts = vec![text_opt("", i18n::pick(lang, "会话分区（默认）", "Chat Space (Default)"))];
                for grp in &self.state.session_groups {
                    opts.push(text_opt(format!("g:{}", grp.id), format!("{} · {}", i18n::pick(lang, "分组", "Group"), grp.name)));
                }
                for pr in &self.state.projects {
                    opts.push(text_opt(
                        format!("p:{}", pr.id),
                        format!("{} · {}", i18n::pick(lang, "项目", "Project"), pr.alias.as_deref().unwrap_or(&pr.name)),
                    ));
                }
                ScheduleDropdownData {
                    current_value: cur_val,
                    current_label: cur,
                    current_agent_icon: None,
                    options: opts,
                }
            }
            "rollover" => {
                let (cur_val, cur) = match d.rollover_max_turns {
                    20 => ("20", i18n::pick(lang, "满 20 轮自动携带摘要轮转", "Rollover every 20 turns")),
                    50 => ("50", i18n::pick(lang, "满 50 轮自动携带摘要轮转", "Rollover every 50 turns")),
                    _ => ("0", i18n::pick(lang, "保持同一会话连续", "Keep continuous")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("0", i18n::pick(lang, "保持同一会话连续", "Keep continuous")),
                        text_opt("20", i18n::pick(lang, "满 20 轮自动携带摘要轮转", "Rollover every 20 turns")),
                        text_opt("50", i18n::pick(lang, "满 50 轮自动携带摘要轮转", "Rollover every 50 turns")),
                    ],
                }
            }
            "lookback" => {
                let (cur_val, cur) = match d.lookback_hours {
                    24 => ("24", i18n::pick(lang, "近 24 小时", "Last 24 hours")),
                    168 => ("168", i18n::pick(lang, "近 7 天", "Last 7 days")),
                    720 => ("720", i18n::pick(lang, "近 30 天", "Last 30 days")),
                    _ => ("0", i18n::pick(lang, "全部历史", "All history")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("24", i18n::pick(lang, "近 24 小时", "Last 24 hours")),
                        text_opt("168", i18n::pick(lang, "近 7 天", "Last 7 days")),
                        text_opt("720", i18n::pick(lang, "近 30 天", "Last 30 days")),
                        text_opt("0", i18n::pick(lang, "全部历史", "All history")),
                    ],
                }
            }
            "scope" => {
                let (cur_val, cur) = if let Some(pid) = d.scope_project_id.as_deref() {
                    self.state
                        .projects
                        .iter()
                        .find(|pr| pr.id == pid)
                        .map(|pr| {
                            (
                                format!("p:{pid}"),
                                format!("{} · {}", i18n::pick(lang, "仅项目", "Project"), pr.alias.as_deref().unwrap_or(&pr.name)),
                            )
                        })
                        .unwrap_or_else(|| (String::new(), i18n::pick(lang, "全部已启用 Agent 会话", "All enabled Agent threads").to_owned()))
                } else if let Some(gid) = d.scope_group_id.as_deref() {
                    self.state
                        .session_groups
                        .iter()
                        .find(|g| g.id == gid)
                        .map(|g| (format!("g:{gid}"), format!("{} · {}", i18n::pick(lang, "仅分组", "Group"), g.name)))
                        .unwrap_or_else(|| (String::new(), i18n::pick(lang, "全部已启用 Agent 会话", "All enabled Agent threads").to_owned()))
                } else {
                    (String::new(), i18n::pick(lang, "全部已启用 Agent 会话", "All enabled Agent threads").to_owned())
                };
                let mut opts = vec![text_opt("", i18n::pick(lang, "全部已启用 Agent 会话", "All enabled Agent threads"))];
                for pr in &self.state.projects {
                    opts.push(text_opt(
                        format!("p:{}", pr.id),
                        format!("{} · {}", i18n::pick(lang, "仅项目", "Project"), pr.alias.as_deref().unwrap_or(&pr.name)),
                    ));
                }
                for grp in &self.state.session_groups {
                    opts.push(text_opt(format!("g:{}", grp.id), format!("{} · {}", i18n::pick(lang, "仅分组", "Group"), grp.name)));
                }
                ScheduleDropdownData {
                    current_value: cur_val,
                    current_label: cur,
                    current_agent_icon: None,
                    options: opts,
                }
            }
            "unattended" => {
                let cur_val = match d.unattended {
                    UnattendedPolicy::ReadOnly => "ro",
                    UnattendedPolicy::WorktreeSandbox => "wt",
                    UnattendedPolicy::PauseOnApproval => "ap",
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: i18n::unattended_policy_label(lang, d.unattended).into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("ro", i18n::unattended_policy_label(lang, UnattendedPolicy::ReadOnly)),
                        text_opt("wt", i18n::unattended_policy_label(lang, UnattendedPolicy::WorktreeSandbox)),
                        text_opt("ap", i18n::unattended_policy_label(lang, UnattendedPolicy::PauseOnApproval)),
                    ],
                }
            }
            "missed" => {
                let (cur_val, cur) = match d.missed_run {
                    MissedRunPolicy::Skip => ("skip", i18n::pick(lang, "跳过", "Skip")),
                    MissedRunPolicy::RunOnceOnWake => ("wake", i18n::pick(lang, "唤醒后补跑一次", "Run once on wake")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("skip", i18n::pick(lang, "跳过", "Skip")),
                        text_opt("wake", i18n::pick(lang, "唤醒后补跑一次", "Run once on wake")),
                    ],
                }
            }
            "conc" => {
                let (cur_val, cur) = match d.concurrency {
                    ConcurrencyPolicy::Skip => ("skip", i18n::pick(lang, "重叠时跳过", "Skip overlapping")),
                    ConcurrencyPolicy::Queue => ("queue", i18n::pick(lang, "重叠时排队", "Queue behind active")),
                };
                ScheduleDropdownData {
                    current_value: cur_val.into(),
                    current_label: cur.into(),
                    current_agent_icon: None,
                    options: vec![
                        text_opt("skip", i18n::pick(lang, "重叠时跳过", "Skip overlapping")),
                        text_opt("queue", i18n::pick(lang, "重叠时排队", "Queue behind active")),
                    ],
                }
            }
            _ => ScheduleDropdownData {
                current_value: String::new(),
                current_label: String::new(),
                current_agent_icon: None,
                options: Vec::new(),
            },
        }
    }
}
