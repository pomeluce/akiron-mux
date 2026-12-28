//! Scheduled Tasks & Automation Inbox controllers (`TL-03`, `SB-05`).

use akmux_protocol::*;

use crate::state::WorkspaceState;

impl WorkspaceState
{
    pub fn refresh_automations(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        if let Ok(RpcResponse::ScheduledTasks(tasks)) = client.call(RpcRequest::ListScheduledTasks) {
            self.scheduled_tasks = tasks;
        }
        if let Ok(RpcResponse::AutomationInbox(inbox)) = client.call(RpcRequest::ListAutomationInbox) {
            self.automation_inbox = inbox;
        }
        Ok(())
    }

    pub fn attach_schedule_to_active_thread(
        &mut self,
        title: String,
        prompt_or_goal: String,
        recurrence: ScheduleRecurrence,
        enable_workspace_mcp: bool,
    ) -> Result<ScheduledTask, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let active = self
            .active_thread
            .as_ref()
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active thread selected"))?;
        let now = chrono::Utc::now().to_rfc3339();
        let seq_tag = self.scheduled_tasks.len() + 1;
        let task = ScheduledTask {
            id: format!("sched-{}-{seq_tag}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()),
            title,
            prompt_or_goal,
            agent: active.summary.agent,
            model: active.model.clone(),
            reasoning_effort: active.reasoning_effort.clone(),
            recurrence,
            repeat_enabled: true,
            timezone: "UTC".into(),
            start_at: None,
            end_at: None,
            enabled: true,
            paused_reason: None,
            target: ScheduleExecutionTarget::ThreadBound {
                thread_id: active.summary.id.clone(),
                rollover: ContextRolloverPolicy::KeepContinuous,
            },
            concurrency: ConcurrencyPolicy::Queue,
            missed_run: self.host_workspace_settings.schedule_default_missed_run,
            unattended: self.host_workspace_settings.schedule_default_unattended,
            notification_policy: ScheduleNotificationPolicy::Important,
            max_duration_secs: 600,
            workspace_inspection: WorkspaceInspectionScope {
                enabled: enable_workspace_mcp,
                lookback_hours: 24,
                project_ids: vec![],
                group_ids: vec![],
            },
            enable_browser_mcp: false,
            next_run_at: None,
            last_run_at: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let res = client.call(RpcRequest::SaveScheduledTask { task: Box::new(task) });
        match self.record_error(res)? {
            RpcResponse::ScheduledTask(saved) => {
                let saved = *saved;
                self.scheduled_tasks.insert(0, saved.clone());
                let _ = self.refresh_automations();
                Ok(saved)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected SaveScheduledTask response")),
        }
    }

    pub fn save_scheduled_task(&mut self, task: ScheduledTask) -> Result<ScheduledTask, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::SaveScheduledTask { task: Box::new(task) });
        match self.record_error(res)? {
            RpcResponse::ScheduledTask(saved) => {
                let saved = *saved;
                self.scheduled_tasks.retain(|t| t.id != saved.id);
                self.scheduled_tasks.insert(0, saved.clone());
                let _ = self.refresh_automations();
                Ok(saved)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected SaveScheduledTask response")),
        }
    }

    pub fn toggle_scheduled_task(&mut self, task_id: &str, enabled: bool) -> Result<(), RpcError>
    {
        let mut task = self
            .scheduled_tasks
            .iter()
            .find(|t| t.id == task_id)
            .cloned()
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, task_id))?;
        task.enabled = enabled;
        if enabled {
            task.paused_reason = None;
        }
        let _ = self.save_scheduled_task(task)?;
        Ok(())
    }

    pub fn delete_scheduled_task(&mut self, task_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.record_error(client.call(RpcRequest::DeleteScheduledTask { task_id: task_id.to_owned() }))?;
        self.scheduled_tasks.retain(|t| t.id != task_id);
        Ok(())
    }

    pub fn run_scheduled_task_now(&mut self, task_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::RunScheduledTaskNow { task_id: task_id.to_owned() });
        self.record_error(res)?;
        let _ = self.refresh_automations();
        Ok(())
    }
}
