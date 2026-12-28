//! Deterministic in-memory `HostClient` adapter for headless Desktop tests & offline fallback.

mod browser_plugins;
mod seed;
mod workspace;

use std::path::Path;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;

use super::HostClient;
use seed::{build_seeded_data, InMemoryHostData};

#[derive(Clone)]
pub struct InMemoryHostAdapter
{
    inner: Arc<Mutex<InMemoryHostData>>,
}

impl InMemoryHostAdapter
{
    pub fn seeded(host_id: &str, display_name: &str, kind: HostKind) -> Self
    {
        Self {
            inner: Arc::new(Mutex::new(build_seeded_data(host_id, display_name, kind))),
        }
    }

    pub fn set_thread_active_status(&self, thread_id: &str, status: Option<TurnStatus>)
    {
        let mut data = self.inner.lock().unwrap();
        if let Some(t) = data.threads.iter_mut().find(|t| t.summary.id == thread_id) {
            t.summary.active_turn_status = status;
        }
    }

    pub fn push_event(&self, event: RpcEvent)
    {
        let mut data = self.inner.lock().unwrap();
        data.seq += 1;
        let seq = data.seq;
        let host_id = data.info.host_id.clone();
        data.events.push_back(RpcEventEnvelope {
            event_seq: seq,
            host_id,
            timestamp: chrono::Utc::now().to_rfc3339(),
            event,
        });
    }
}

impl HostClient for InMemoryHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.inner.lock().unwrap().info.clone()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        let mut data = self.inner.lock().unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        match request {
            RpcRequest::HostPing => Ok(RpcResponse::Pong { server_time: now }),
            RpcRequest::HostGetInfo => Ok(RpcResponse::HostInfo(Box::new(data.info.clone()))),
            RpcRequest::DaemonShutdown => Ok(RpcResponse::Ok),
            RpcRequest::ListSessionGroups => Ok(RpcResponse::SessionGroups(data.groups.clone())),
            RpcRequest::CreateSessionGroup { name } => {
                let grp = SessionGroup {
                    id: format!("grp-{}", data.groups.len() + 1),
                    name: name.trim().to_owned(),
                    sort_order: data.groups.len() as i32,
                    collapsed: false,
                    created_at: now.clone(),
                    updated_at: now,
                };
                data.groups.push(grp.clone());
                Ok(RpcResponse::SessionGroup(grp))
            }
            RpcRequest::UpdateSessionGroup(UpdateSessionGroupParams { id, name, collapsed, sort_order }) => {
                let grp = data.groups.iter_mut().find(|g| g.id == id).ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, id))?;
                if let Some(n) = name {
                    grp.name = n;
                }
                if let Some(c) = collapsed {
                    grp.collapsed = c;
                }
                if let Some(s) = sort_order {
                    grp.sort_order = s;
                }
                Ok(RpcResponse::SessionGroup(grp.clone()))
            }
            RpcRequest::DeleteSessionGroup { id } => {
                data.groups.retain(|g| g.id != id);
                for t in &mut data.threads {
                    if t.summary.group_id.as_deref() == Some(id.as_str()) {
                        t.summary.group_id = None;
                    }
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::ListProjects => Ok(RpcResponse::Projects(data.projects.clone())),
            RpcRequest::RegisterProject(RegisterProjectParams { root_path, alias }) => {
                let proj = Project {
                    id: format!("proj-{}", data.projects.len() + 1),
                    name: Path::new(&root_path).file_name().and_then(|s| s.to_str()).unwrap_or("project").to_owned(),
                    root_path,
                    alias,
                    pinned: false,
                    default_branch: Some("main".into()),
                    current_branch: Some("main".into()),
                    is_dirty: false,
                    setup_hook: None,
                    created_at: now.clone(),
                    updated_at: now,
                };
                data.projects.push(proj.clone());
                Ok(RpcResponse::Project(proj))
            }
            RpcRequest::RemoveProject { id } => {
                data.projects.retain(|p| p.id != id);
                Ok(RpcResponse::Ok)
            }
            RpcRequest::UpdateProject(UpdateProjectParams { id, alias, pinned, setup_hook }) => {
                let p = data.projects.iter_mut().find(|p| p.id == id).ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, id))?;
                if let Some(a) = alias {
                    p.alias = if a.trim().is_empty() { None } else { Some(a.trim().to_owned()) };
                }
                if let Some(pin) = pinned {
                    p.pinned = pin;
                }
                if let Some(hook) = setup_hook {
                    p.setup_hook = if hook.trim().is_empty() { None } else { Some(hook) };
                }
                Ok(RpcResponse::Project(p.clone()))
            }
            RpcRequest::ListThreads { include_archived } => Ok(RpcResponse::Threads(
                data.threads
                    .iter()
                    .filter(|t| (include_archived || !t.summary.archived) && data.info.enabled_agents.contains(&t.summary.agent))
                    .map(|t| t.summary.clone())
                    .collect(),
            )),
            RpcRequest::GetThread { thread_id } => {
                let t = data
                    .threads
                    .iter()
                    .find(|t| t.summary.id == thread_id)
                    .cloned()
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
                Ok(RpcResponse::Thread(Box::new(t)))
            }
            RpcRequest::CreateThread(p) => {
                let CreateThreadParams {
                    agent,
                    title,
                    space,
                    group_id,
                    project_id,
                    use_worktree,
                    model,
                    reasoning_effort,
                    permission_mode,
                    ..
                } = *p;
                let id = format!("thr-{}", data.threads.len() + 1);
                let cwd = project_id
                    .as_deref()
                    .and_then(|pid| data.projects.iter().find(|p| p.id == pid).map(|p| p.root_path.clone()))
                    .unwrap_or_else(|| data.info.general_root_dir.clone());
                let effective_perm = permission_mode.unwrap_or(data.workspace_settings.default_permission_mode);
                let t = Thread {
                    summary: ThreadSummary {
                        id,
                        host_id: data.info.host_id.clone(),
                        agent,
                        native_session_id: None,
                        title: title.unwrap_or_else(|| format!("New {} Thread", agent.display_name())),
                        cwd,
                        space,
                        group_id,
                        project_id,
                        worktree_id: if use_worktree { Some("wt-pending".into()) } else { None },
                        pinned: false,
                        archived: false,
                        read_only_history: false,
                        is_live: false,
                        active_turn_status: None,
                        attention: AttentionState::None,
                        pending_interaction: None,
                        scheduled_task_count: 0,
                        next_schedule_run_at: None,
                        additions: 0,
                        deletions: 0,
                        updated_at: now,
                    },
                    model,
                    reasoning_effort,
                    permission_mode: effective_perm,
                    turns: vec![],
                    queued_turn_count: 0,
                    queued_turns: vec![],
                    last_event_seq: data.seq,
                    context_usage: None,
                    locked_in_other_app: false,
                    locked_by_app: None,
                };
                data.threads.push(t.clone());
                Ok(RpcResponse::Thread(Box::new(t)))
            }
            RpcRequest::MoveThreadToGroup(MoveThreadToGroupParams { thread_id, group_id }) => {
                let t = data
                    .threads
                    .iter_mut()
                    .find(|t| t.summary.id == thread_id)
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
                t.summary.space = ThreadSpace::Session;
                t.summary.group_id = group_id;
                t.summary.project_id = None;
                Ok(RpcResponse::Thread(Box::new(t.clone())))
            }
            RpcRequest::UpdateThreadMeta(p) => {
                let UpdateThreadMetaParams {
                    thread_id,
                    title,
                    pinned,
                    archived,
                    permission_mode,
                    model,
                    reasoning_effort,
                } = *p;
                if let Some(t) = data.threads.iter_mut().find(|t| t.summary.id == thread_id) {
                    if let Some(ti) = title {
                        t.summary.title = ti;
                    }
                    if let Some(pin) = pinned {
                        t.summary.pinned = pin;
                    }
                    if let Some(a) = archived {
                        t.summary.archived = a;
                    }
                    if let Some(pm) = permission_mode {
                        t.permission_mode = pm;
                    }
                    if let Some(m) = model {
                        t.model = Some(m);
                    }
                    if let Some(eff) = reasoning_effort {
                        t.reasoning_effort = Some(eff);
                    }
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::DeleteThread(DeleteThreadParams { thread_id, .. }) => {
                data.threads.retain(|t| t.summary.id != thread_id);
                Ok(RpcResponse::Ok)
            }
            RpcRequest::SendTurn(p) => {
                let SendTurnParams {
                    thread_id,
                    text,
                    browser_annotations,
                    ..
                } = *p;
                let t = data
                    .threads
                    .iter_mut()
                    .find(|t| t.summary.id == thread_id)
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?;
                let turn_id = format!("turn-{}", t.turns.len() + t.queued_turns.len() + 1);
                if matches!(t.summary.active_turn_status, Some(TurnStatus::Running | TurnStatus::WaitingApproval)) {
                    t.queued_turns.push(QueuedTurnPreview {
                        turn_id: turn_id.clone(),
                        text,
                        attachments: vec![],
                        browser_annotations,
                    });
                    t.queued_turn_count = t.queued_turns.len() as u32;
                    return Ok(RpcResponse::TurnQueued {
                        thread_id,
                        turn_id,
                        queued_position: t.queued_turn_count,
                    });
                }
                let items = if akmux_protocol::extract_compact_instructions(&text).is_some() {
                    vec![CanonicalTimelineItem::ContextCompaction {
                        id: format!("cmp-{turn_id}"),
                        status: ToolCallStatus::Completed,
                        tokens_before: None,
                        tokens_after: None,
                        error: None,
                    }]
                } else {
                    vec![
                        CanonicalTimelineItem::UserMessage {
                            id: format!("u-{turn_id}"),
                            text: text.clone(),
                            attachments: vec![],
                            browser_annotations: vec![],
                        },
                        CanonicalTimelineItem::AssistantMarkdown {
                            id: format!("a-{turn_id}"),
                            markdown: format!("Received on `{}`: {text}", t.summary.agent.display_name()),
                        },
                    ]
                };
                t.turns.push(Turn {
                    id: turn_id.clone(),
                    status: TurnStatus::Completed,
                    started_at: now.clone(),
                    completed_at: Some(now),
                    items,
                    error: None,
                });
                Ok(RpcResponse::TurnQueued {
                    thread_id,
                    turn_id,
                    queued_position: 0,
                })
            }
            RpcRequest::RecallQueuedTurn { thread_id, turn_id } => {
                let t = data
                    .threads
                    .iter_mut()
                    .find(|t| t.summary.id == thread_id)
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?;
                let recalled = match turn_id.as_deref() {
                    Some(tid) => t.queued_turns.iter().position(|q| q.turn_id == tid).map(|i| t.queued_turns.remove(i)),
                    None => t.queued_turns.pop(),
                };
                t.queued_turn_count = t.queued_turns.len() as u32;
                Ok(RpcResponse::QueuedTurnRecalled {
                    thread_id,
                    recalled,
                    queued_turns: t.queued_turns.clone(),
                })
            }
            RpcRequest::RespondApproval(RespondApprovalParams { thread_id, approval_id, decision }) => {
                let t = data
                    .threads
                    .iter_mut()
                    .find(|t| t.summary.id == thread_id)
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
                for turn in &mut t.turns {
                    for item in &mut turn.items {
                        if let CanonicalTimelineItem::ApprovalRequest { approval_id: aid, resolution, .. } = item {
                            if aid == &approval_id {
                                *resolution = Some(ApprovalResolution {
                                    option_id: decision.option_id.clone(),
                                    resolved_at: now.clone(),
                                    resolved_by: Some("user".into()),
                                    note: decision.note.clone(),
                                });
                            }
                        }
                    }
                }
                t.summary.attention = AttentionState::None;
                t.summary.pending_interaction = None;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RespondQuestion(RespondQuestionParams {
                thread_id,
                question_request_id,
                response,
            }) => {
                let t = data
                    .threads
                    .iter_mut()
                    .find(|t| t.summary.id == thread_id)
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
                for turn in &mut t.turns {
                    for item in &mut turn.items {
                        if let CanonicalTimelineItem::UserQuestionRequest {
                            question_request_id: qid,
                            resolution,
                            ..
                        } = item
                        {
                            if qid == &question_request_id {
                                *resolution = Some(QuestionResolution {
                                    answers: response.answers.clone(),
                                    cancelled: response.cancelled,
                                    resolved_at: now.clone(),
                                    resolved_by: Some("user".into()),
                                });
                            }
                        }
                    }
                    if turn.status == TurnStatus::WaitingApproval {
                        turn.status = TurnStatus::Running;
                    }
                }
                t.summary.attention = AttentionState::None;
                t.summary.pending_interaction = None;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GetHostVaultStatus => Ok(RpcResponse::HostVaultStatus(data.vault.clone())),
            RpcRequest::ListProviderSnapshots { .. } => Ok(RpcResponse::ProviderSnapshots(data.providers.clone())),
            RpcRequest::SaveProviderProfile(p) => {
                let SaveProviderProfileParams { agent, profile, make_active, .. } = *p;
                if let Some(snap) = data.providers.iter_mut().find(|s| s.agent == agent) {
                    if let Some(existing) = snap.profiles.iter_mut().find(|p| p.id == profile.id) {
                        *existing = profile.clone();
                    } else {
                        snap.profiles.push(profile.clone());
                    }
                    if make_active {
                        snap.active_profile_id = Some(profile.id);
                    }
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::PreviewProviderApply(PreviewProviderApplyParams { agent, profile_id, .. }) => Ok(RpcResponse::ProviderApplyPreview(ProviderApplyPreview {
                agent,
                profile_id,
                files: vec![],
                managed_changes: vec![],
                secret_changes: vec![],
                warnings: vec![],
                sync: ProviderSyncStateDto::InSync,
            })),
            RpcRequest::ApplyProviderProfile(ApplyProviderProfileParams { agent, profile_id, .. }) => Ok(RpcResponse::ProviderApplyOutcome(ProviderApplyOutcome {
                agent,
                profile_id,
                backup_id: Some("bak-mem-1".into()),
                files_written: vec![],
                warnings: vec![],
                active_turn_count: 0,
            })),
            RpcRequest::ListProviderBackups { .. } => Ok(RpcResponse::ProviderBackups(vec![])),
            RpcRequest::DeleteProviderProfile(ProviderProfileKeyParams { agent, profile_id }) => {
                if let Some(snap) = data.providers.iter_mut().find(|s| s.agent == agent) {
                    snap.profiles.retain(|p| p.id != profile_id);
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::SaveScheduledTask { task } => Ok(RpcResponse::ScheduledTask(task)),
            RpcRequest::ListScheduledTasks => Ok(RpcResponse::ScheduledTasks(vec![])),
            RpcRequest::ListAutomationInbox => Ok(RpcResponse::AutomationInbox(vec![])),
            RpcRequest::ListAuthorizedDevices => Ok(RpcResponse::AuthorizedDevices(data.devices.clone())),
            RpcRequest::RevokeAuthorizedDevice { device_id } => {
                let before = data.devices.len();
                data.devices.retain(|d| d.device_id != device_id);
                if data.devices.len() == before {
                    return Err(RpcError::new(RpcErrorCode::NotFound, device_id));
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::CreatePairingOffer { relay_url } => {
                data.pairing_seq += 1;
                let expires = (chrono::Utc::now() + chrono::Duration::seconds(60)).to_rfc3339();
                let offer = PairingOffer {
                    protocol_version: PROTOCOL_VERSION,
                    host_id: data.info.host_id.clone(),
                    host_display_name: data.info.display_name.clone(),
                    host_static_pubkey: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".into(),
                    pairing_token: format!("tok-mem-{}", data.pairing_seq),
                    direct_endpoints: vec!["ws://127.0.0.1:48291".into()],
                    relay_url,
                    expires_at: expires,
                };
                let uri = offer.encode_uri().unwrap_or_default();
                Ok(RpcResponse::PairingOffer { offer, uri })
            }
            RpcRequest::RegisterDevicePushToken(RegisterDevicePushTokenParams { device_id, .. }) => {
                if let Some(d) = data.devices.iter_mut().find(|d| d.device_id == device_id) {
                    d.push_registered = true;
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::UnregisterDevicePushToken { device_id } => {
                if let Some(d) = data.devices.iter_mut().find(|d| d.device_id == device_id) {
                    d.push_registered = false;
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::GetEnabledAgents => Ok(RpcResponse::EnabledAgents(data.info.enabled_agents.clone())),
            RpcRequest::SetEnabledAgents { agents } => {
                data.info.enabled_agents = agents.clone();
                for snap in &mut data.providers {
                    snap.enabled = agents.contains(&snap.agent);
                }
                Ok(RpcResponse::EnabledAgents(agents))
            }
            other => workspace::handle_workspace_request(&mut data, now, other),
        }
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.inner.lock().unwrap().events.drain(..).collect()
    }
}
