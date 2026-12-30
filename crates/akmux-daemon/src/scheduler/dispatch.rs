use std::sync::Arc;
use std::time::Duration;

use akmux_protocol::*;

use super::recurrence::{evaluate_due, DueEvaluation};
use crate::drivers::BoxFuture;
use crate::engine::{DaemonEngine, ThreadMcpPolicy};

impl DaemonEngine
{
    /// Starts the persistent background maintenance ticker inside `akmuxd` using a `Weak`
    /// engine handle (terminates automatically when the daemon shuts down).
    /// Drives both Scheduled Tasks and idle Chromium TTL reclamation.
    pub fn spawn_scheduler_ticker(self: &Arc<Self>)
    {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            loop {
                interval.tick().await;
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                let _ = engine.browser.reclaim_idle_sessions();
                let _ = engine.tick_scheduler().await;
            }
        });
    }

    pub async fn tick_scheduler(self: &Arc<Self>) -> Result<usize, RpcError>
    {
        let now = self.clock.now_utc();
        let tasks = self.storage.list_scheduled_tasks().map_err(crate::engine::map_storage_err)?;
        let mut fired = 0usize;

        for mut task in tasks {
            let eval = match evaluate_due(&task, now) {
                Ok(e) => e,
                Err(err) => {
                    task.enabled = false;
                    task.paused_reason = Some(err);
                    task.updated_at = now.to_rfc3339();
                    let _ = self.storage.save_scheduled_task(&task);
                    continue;
                }
            };

            match eval {
                DueEvaluation::NotDue => {}
                DueEvaluation::InitializeNext { next_at } => {
                    task.next_run_at = next_at.map(|d| d.to_rfc3339());
                    if task.next_run_at.is_none() {
                        task.enabled = false;
                    }
                    task.updated_at = now.to_rfc3339();
                    let _ = self.storage.save_scheduled_task(&task);
                }
                DueEvaluation::Expired => {
                    task.enabled = false;
                    task.next_run_at = None;
                    task.updated_at = now.to_rfc3339();
                    let _ = self.storage.save_scheduled_task(&task);
                }
                DueEvaluation::SkipMissed { next_after } => {
                    task.next_run_at = next_after.map(|d| d.to_rfc3339());
                    task.updated_at = now.to_rfc3339();
                    let _ = self.storage.save_scheduled_task(&task);
                }
                DueEvaluation::FireNow { next_after } => {
                    task.last_run_at = Some(now.to_rfc3339());
                    task.next_run_at = next_after.map(|d| d.to_rfc3339());
                    if task.next_run_at.is_none() {
                        task.enabled = false;
                    }
                    task.updated_at = now.to_rfc3339();
                    let _ = self.storage.save_scheduled_task(&task);

                    // Isolate per-task dispatch failures so one failing task never aborts other due tasks!
                    if self.dispatch_scheduled_task(task).await.is_ok() {
                        fired += 1;
                    }
                }
            }
        }
        Ok(fired)
    }

    pub fn run_scheduled_task_now<'a>(self: &'a Arc<Self>, task_id: &'a str) -> BoxFuture<'a, Result<ScheduleRunRecord, RpcError>>
    {
        Box::pin(async move {
            let task = self
                .storage
                .list_scheduled_tasks()
                .map_err(crate::engine::map_storage_err)?
                .into_iter()
                .find(|t| t.id == task_id)
                .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("scheduled task {task_id}")))?;
            self.dispatch_scheduled_task(task).await
        })
    }

    async fn dispatch_scheduled_task(self: &Arc<Self>, mut task: ScheduledTask) -> Result<ScheduleRunRecord, RpcError>
    {
        if !self.is_agent_enabled(task.agent) {
            let reason = format!("{} is disabled in Settings", task.agent.display_name());
            task.enabled = false;
            task.paused_reason = Some(reason.clone());
            task.updated_at = self.clock.now_utc().to_rfc3339();
            let _ = self.storage.save_scheduled_task(&task);
            self.publish_automation_inbox();
            return Err(RpcError::new(RpcErrorCode::Unsupported, reason));
        }
        let now_str = self.clock.now_utc().to_rfc3339();
        let run_id = format!("srun-{}", uuid::Uuid::new_v4());

        let already_running = {
            let mut rt = self.scheduler.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "scheduler lock poisoned"))?;
            if rt.active_tasks.contains(&task.id) {
                if task.concurrency == ConcurrencyPolicy::Queue {
                    rt.queued_followups.insert(task.id.clone(), true);
                }
                true
            } else {
                rt.active_tasks.insert(task.id.clone());
                false
            }
        };

        if already_running {
            let rec = ScheduleRunRecord {
                id: run_id,
                task_id: task.id.clone(),
                task_title: task.title.clone(),
                thread_id: None,
                worktree_id: None,
                status: if task.concurrency == ConcurrencyPolicy::Skip {
                    ScheduleRunStatus::Cancelled
                } else {
                    ScheduleRunStatus::Pending
                },
                summary: if task.concurrency == ConcurrencyPolicy::Skip {
                    "Skipped overlapping trigger (previous run still active).".into()
                } else {
                    "Queued behind active scheduled run.".into()
                },
                error: None,
                triggered_at: now_str.clone(),
                completed_at: Some(now_str),
            };
            let _ = self.storage.save_schedule_run(&rec);
            self.publish_automation_inbox();
            return Ok(rec);
        }

        let target_result = self.resolve_schedule_target(&mut task).await;
        let (thread_id, worktree_id, rollover_seed) = match target_result {
            Ok(resolved) => resolved,
            Err(err) => {
                self.release_active_task(&task.id);
                let rec = ScheduleRunRecord {
                    id: run_id,
                    task_id: task.id.clone(),
                    task_title: task.title.clone(),
                    thread_id: None,
                    worktree_id: None,
                    status: ScheduleRunStatus::Failed,
                    summary: String::new(),
                    error: Some(err.message),
                    triggered_at: now_str.clone(),
                    completed_at: Some(now_str),
                };
                let _ = self.storage.save_schedule_run(&rec);
                self.publish_automation_inbox();
                return Ok(rec);
            }
        };

        let mut record = ScheduleRunRecord {
            id: run_id,
            task_id: task.id.clone(),
            task_title: task.title.clone(),
            thread_id: thread_id.clone(),
            worktree_id: worktree_id.clone(),
            status: ScheduleRunStatus::Running,
            summary: String::new(),
            error: None,
            triggered_at: now_str,
            completed_at: None,
        };
        let _ = self.storage.save_schedule_run(&record);
        self.publish_automation_inbox();

        let max_dur = Duration::from_secs(if task.max_duration_secs == 0 { 600 } else { task.max_duration_secs });
        let engine = self.clone();
        let task_clone = task.clone();
        let record_clone = record.clone();

        tokio::spawn(async move {
            let mut rec = record_clone;
            if let Some(tid) = thread_id {
                // Enforce real UnattendedPolicy + MCP policy at the DriverStartRequest seam!
                if let Ok(mut policies) = engine.thread_mcp_policies.lock() {
                    policies.insert(
                        tid.clone(),
                        ThreadMcpPolicy {
                            workspace_inspection: if task_clone.workspace_inspection.enabled {
                                Some(task_clone.workspace_inspection.clone())
                            } else {
                                None
                            },
                            enable_browser_mcp: task_clone.enable_browser_mcp,
                            unattended_policy: Some(task_clone.unattended),
                        },
                    );
                }

                let mut prompt = String::new();
                if let Some(seed) = rollover_seed {
                    prompt.push_str(&format!("[Prior Period Context Summary]\n{seed}\n\n"));
                }
                if task_clone.workspace_inspection.enabled {
                    let digest = engine.build_cross_agent_session_digest(&task_clone.workspace_inspection);
                    if !digest.is_empty() {
                        prompt.push_str(&digest);
                        prompt.push_str("\n\n");
                    }
                }
                prompt.push_str(&task_clone.prompt_or_goal);

                match engine
                    .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
                        thread_id: tid.clone(),
                        text: prompt,
                        attachment_ids: vec![],
                        browser_annotations: vec![],
                        model: task_clone.model.clone(),
                        reasoning_effort: task_clone.reasoning_effort.clone(),
                        permission_mode: None,
                        immediate: false,
                    })))
                    .await
                {
                    Ok(RpcResponse::TurnQueued { turn_id, .. }) => match engine.wait_for_turn_completion(&tid, &turn_id, max_dur).await {
                        Ok((TurnStatus::Completed, _, summary)) => {
                            rec.status = ScheduleRunStatus::Completed;
                            rec.summary = summary;
                        }
                        Ok((status, err, _)) => {
                            rec.status = ScheduleRunStatus::Failed;
                            rec.error = err.or_else(|| Some(format!("turn ended with status {status:?}")));
                        }
                        Err(err) => {
                            let _ = engine.handle_rpc(RpcRequest::CancelTurn { thread_id: tid.clone() }).await;
                            rec.status = ScheduleRunStatus::Failed;
                            rec.error = Some(err.message);
                        }
                    },
                    Ok(_) => {
                        rec.status = ScheduleRunStatus::Failed;
                        rec.error = Some("unexpected SendTurn response".into());
                    }
                    Err(e) => {
                        rec.status = ScheduleRunStatus::Failed;
                        rec.error = Some(e.message);
                    }
                }
            }

            rec.completed_at = Some(engine.clock.now_utc().to_rfc3339());
            let _ = engine.storage.save_schedule_run(&rec);
            let should_notify = match task_clone.notification_policy {
                ScheduleNotificationPolicy::Important => true,
                ScheduleNotificationPolicy::FailuresOnly => rec.status != ScheduleRunStatus::Completed,
                ScheduleNotificationPolicy::Silent => false,
            };
            if should_notify {
                let push_kind = if rec.status == ScheduleRunStatus::Completed {
                    PushEventKind::ScheduledRunCompleted
                } else {
                    PushEventKind::ScheduledRunFailed
                };
                engine.push.notify(
                    &engine.storage,
                    engine.clock.as_ref(),
                    &engine.host_info.host_id,
                    &engine.host_info.display_name,
                    push_kind,
                    rec.task_title.clone(),
                    rec.error.clone().or_else(|| (!rec.summary.is_empty()).then(|| rec.summary.clone())),
                    rec.thread_id.clone(),
                    None,
                    Some(&task_clone.id),
                );
            }
            let follow_up = engine.release_active_task(&task_clone.id);
            engine.publish_automation_inbox();

            if follow_up {
                let _ = engine.run_scheduled_task_now(&task_clone.id).await;
            }
        });

        record.summary = "Dispatched".into();
        Ok(record)
    }

    fn release_active_task(&self, task_id: &str) -> bool
    {
        if let Ok(mut rt) = self.scheduler.lock() {
            rt.active_tasks.remove(task_id);
            rt.queued_followups.remove(task_id).unwrap_or(false)
        } else {
            false
        }
    }

    pub fn build_automation_inbox(&self) -> Vec<AutomationInboxItem>
    {
        let mut items = Vec::new();

        if let Ok(tasks) = self.storage.list_scheduled_tasks() {
            for t in tasks {
                if !t.enabled && t.paused_reason.is_some() {
                    items.push(AutomationInboxItem {
                        id: format!("orphan-{}", t.id),
                        kind: AutomationInboxKind::ScheduledTaskPaused,
                        title: t.title,
                        status: ScheduleRunStatus::Failed,
                        summary: t.paused_reason.unwrap_or_default(),
                        thread_id: match t.target {
                            ScheduleExecutionTarget::ThreadBound { thread_id, .. } => Some(thread_id),
                            _ => None,
                        },
                        task_id: Some(t.id),
                        needs_attention: true,
                        updated_at: t.updated_at,
                    });
                }
            }
        }

        if let Ok(runs) = self.storage.list_schedule_runs(50) {
            for r in runs {
                items.push(AutomationInboxItem {
                    id: r.id,
                    kind: AutomationInboxKind::ScheduleRun,
                    title: r.task_title,
                    status: r.status,
                    summary: if let Some(err) = r.error { err } else { r.summary },
                    thread_id: r.thread_id,
                    task_id: Some(r.task_id),
                    needs_attention: r.status == ScheduleRunStatus::Failed,
                    updated_at: r.completed_at.unwrap_or(r.triggered_at),
                });
            }
        }

        items.sort_by(|a, b| b.needs_attention.cmp(&a.needs_attention).then_with(|| b.updated_at.cmp(&a.updated_at)));
        items
    }

    pub fn publish_automation_inbox(&self)
    {
        let items = self.build_automation_inbox();
        self.events.publish(RpcEvent::AutomationInboxUpdated { items });
    }
}
