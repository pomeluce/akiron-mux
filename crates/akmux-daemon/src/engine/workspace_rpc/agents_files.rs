//! Workspace RPC handlers for Enabled Agents, Model Catalogs, Browser Runtime, Slash Commands, Thread Forking, and Workspace Files.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_browser_err, map_join_err, map_storage_err, DaemonEngine, RpcCallerContext, SETTINGS_KEY_ENABLED_AGENTS};
use crate::files;
use crate::storage::now_rfc3339;

impl DaemonEngine
{
    pub(super) async fn handle_agents_and_files_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::GetEnabledAgents => Ok(RpcResponse::EnabledAgents(self.enabled_agents_vec())),
            RpcRequest::SetEnabledAgents { agents } => {
                let next_set: BTreeSet<AgentKind> = agents.into_iter().collect();
                let next_vec: Vec<AgentKind> = next_set.iter().copied().collect();
                let json = serde_json::to_string(&next_vec).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
                self.storage.set_setting_json(SETTINGS_KEY_ENABLED_AGENTS, &json).map_err(map_storage_err)?;
                if let Ok(mut guard) = self.enabled_agents.lock() {
                    *guard = next_set.clone();
                }

                // Auto-pause enabled ScheduledTasks targeting newly disabled Agents.
                let mut paused_any = false;
                if let Ok(tasks) = self.storage.list_scheduled_tasks() {
                    for mut task in tasks {
                        if task.enabled && !next_set.contains(&task.agent) {
                            task.enabled = false;
                            task.paused_reason = Some(format!("{} was disabled in Settings", task.agent.display_name()));
                            task.updated_at = now_rfc3339();
                            let _ = self.storage.save_scheduled_task(&task);
                            paused_any = true;
                        }
                    }
                }
                if paused_any {
                    self.publish_automation_inbox();
                }

                // Re-scan native history strictly for enabled Agents and broadcast updated state.
                self.run_native_history_scan_blocking().await?;
                let threads = self.list_enabled_threads(false)?;
                let skills_mgr = self.skills.clone();
                let agents = self.agents.clone();
                let enabled_for_skills = next_vec.clone();
                let skills = tokio::task::spawn_blocking(move || skills_mgr.list_skills_with_registry(&agents, &enabled_for_skills, None))
                    .await
                    .map_err(map_join_err)?;

                self.events.publish(RpcEvent::EnabledAgentsUpdated { agents: next_vec.clone() });
                self.events.publish(RpcEvent::ThreadsSnapshotReplaced { threads });
                self.events.publish(RpcEvent::SkillsUpdated { skills });

                if let Ok(providers) = self.require_providers() {
                    let counts = self.active_turn_counts_by_agent();
                    let enabled_snap = next_set.clone();
                    if let Ok(Ok(snaps)) =
                        tokio::task::spawn_blocking(move || providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled_snap.contains(&a))).await
                    {
                        self.events.publish(RpcEvent::ProviderSnapshotsUpdated { snapshots: snaps });
                    }
                }

                Ok(RpcResponse::EnabledAgents(next_vec))
            }
            RpcRequest::ListAgentModels { agent } => {
                if !self.is_agent_enabled(agent) {
                    return Ok(RpcResponse::AgentModels(Vec::new()));
                }
                let Some(adapter) = self.agents.get(agent) else {
                    return Ok(RpcResponse::AgentModels(Vec::new()));
                };
                let snapshots = match self.require_providers() {
                    Ok(providers) => {
                        let counts = self.active_turn_counts_by_agent();
                        let enabled_set = self.enabled_agents_set();
                        tokio::task::spawn_blocking(move || providers.list_snapshots(false, |a| counts.get(&a).copied().unwrap_or(0), |a| enabled_set.contains(&a)))
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .unwrap_or_default()
                    }
                    Err(_) => Vec::new(),
                };
                let models = tokio::task::spawn_blocking(move || adapter.catalog().map(|c| c.list_models(&snapshots)).unwrap_or_default())
                    .await
                    .map_err(map_join_err)?;
                Ok(RpcResponse::AgentModels(models))
            }
            RpcRequest::GetAntigravityModelConfig => {
                let adapter = self.agents.get(AgentKind::Antigravity);
                let cfg = tokio::task::spawn_blocking(move || adapter.and_then(|a| a.global_model().map(|gm| gm.read_global_config())).unwrap_or_default())
                    .await
                    .map_err(map_join_err)?;
                Ok(RpcResponse::AntigravityModelConfig(cfg))
            }
            RpcRequest::SetAntigravityModelConfig(SetAntigravityModelConfigParams {
                model,
                reasoning_effort,
                orchestrator_planner,
                orchestrator_executor,
            }) => {
                self.require_agent_enabled(AgentKind::Antigravity)?;
                let adapter = self
                    .agents
                    .get(AgentKind::Antigravity)
                    .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, "antigravity adapter not registered"))?;
                let cfg = tokio::task::spawn_blocking(move || {
                    adapter
                        .global_model()
                        .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, "global model config unsupported"))?
                        .write_global_config(&model, reasoning_effort.as_deref(), orchestrator_planner.as_deref(), orchestrator_executor.as_deref())
                })
                .await
                .map_err(map_join_err)??;
                self.invalidate_idle_global_model_sessions().await;
                self.events.publish(RpcEvent::AntigravityModelConfigUpdated { config: cfg.clone() });
                Ok(RpcResponse::AntigravityModelConfig(cfg))
            }
            RpcRequest::GetBrowserRuntimeStatus => {
                let status = self.browser.runtime_status();
                Ok(RpcResponse::BrowserRuntimeStatus(status))
            }
            RpcRequest::DownloadBrowserRuntime => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "downloading browser runtime requires a local host session"));
                }
                let status = self.browser.start_runtime_download().map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserRuntimeStatus(status))
            }
            RpcRequest::RemoveBrowserRuntime => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "removing browser runtime requires a local host session"));
                }
                let mgr = self.browser.clone();
                let status = tokio::task::spawn_blocking(move || mgr.remove_managed_runtime())
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserRuntimeStatus(status))
            }
            RpcRequest::ListSlashCommands(ListSlashCommandsParams { agent, cwd }) => {
                if !self.is_agent_enabled(agent) {
                    return Ok(RpcResponse::SlashCommands(Vec::new()));
                }
                let Some(adapter) = self.agents.get(agent) else {
                    return Ok(RpcResponse::SlashCommands(Vec::new()));
                };
                let cwd_pb = match cwd.filter(|s| !s.trim().is_empty()) {
                    Some(c) => Some(PathBuf::from(self.validate_workspace_cwd(&c)?)),
                    None => None,
                };
                let enabled_vec = self.enabled_agents_vec();
                let skills_mgr = self.skills.clone();
                let agents = self.agents.clone();
                let cmds = tokio::task::spawn_blocking(move || {
                    let skills = skills_mgr.list_skills_with_registry(&agents, &enabled_vec, cwd_pb.as_deref());
                    adapter.catalog().map(|c| c.list_slash_commands(&skills, cwd_pb.as_deref())).unwrap_or_default()
                })
                .await
                .map_err(map_join_err)?;
                Ok(RpcResponse::SlashCommands(cmds))
            }
            RpcRequest::ForkThread { thread_id } => {
                let source = self
                    .storage
                    .get_thread(&thread_id)
                    .map_err(map_storage_err)?
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
                self.require_agent_enabled(source.summary.agent)?;
                let hydrated_turns = self.materialize_native_turns(&source).await?;
                let new_id = format!("thr-{}", uuid::Uuid::new_v4());
                let mut forked_summary = source.summary.clone();
                forked_summary.id = new_id.clone();
                forked_summary.native_session_id = None;
                forked_summary.read_only_history = false;
                forked_summary.is_live = false;
                forked_summary.title = format!("{} (Fork)", source.summary.title);
                forked_summary.updated_at = now_rfc3339();
                self.storage
                    .upsert_thread(&forked_summary, source.model.as_deref(), source.reasoning_effort.as_deref())
                    .map_err(map_storage_err)?;
                let _ = self.storage.lock_thread_title(&new_id);
                let mut forked_turns = Vec::with_capacity(hydrated_turns.len());
                for mut turn in hydrated_turns {
                    turn.id = format!("fork-{}", uuid::Uuid::new_v4());
                    turn.parent_turn_id = None;
                    turn.branch_info = None;
                    let _ = self.storage.save_turn(&new_id, &turn);
                    forked_turns.push(turn);
                }
                self.events.publish(RpcEvent::ThreadUpdated(forked_summary.clone()));
                Ok(RpcResponse::Thread(Box::new(Thread {
                    summary: forked_summary,
                    model: source.model,
                    reasoning_effort: source.reasoning_effort,
                    permission_mode: source.permission_mode,
                    turns: forked_turns,
                    queued_turn_count: 0,
                    queued_turns: Vec::new(),
                    last_event_seq: self.events.current_seq(),
                    context_usage: source.context_usage,
                    locked_in_other_app: false,
                    locked_by_app: None,
                })))
            }
            RpcRequest::ListWorkspaceDir(ListWorkspaceDirParams { cwd, rel_path, include_hidden }) => {
                let verified = self.validate_workspace_cwd(&cwd)?;
                let entries = tokio::task::spawn_blocking(move || files::list_workspace_dir(&verified, rel_path.as_deref(), include_hidden))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::WorkspaceDirEntries(entries))
            }
            RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams { cwd, rel_path, max_bytes }) => {
                let verified = self.validate_workspace_cwd(&cwd)?;
                let preview = tokio::task::spawn_blocking(move || files::read_workspace_file(&verified, &rel_path, max_bytes))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::WorkspaceFilePreview(Box::new(preview)))
            }
            RpcRequest::ReadHostFile { path, max_bytes } => {
                let preview = tokio::task::spawn_blocking(move || files::read_host_file(&path, max_bytes)).await.map_err(map_join_err)??;
                Ok(RpcResponse::WorkspaceFilePreview(Box::new(preview)))
            }
            RpcRequest::SetWatchedWorkspace {
                cwd,
                open_rel_path,
                expanded_dirs,
            } => {
                let verified = match cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(raw) => Some(self.validate_workspace_cwd(raw)?),
                    None => None,
                };
                self.set_watched_workspace(verified, open_rel_path, expanded_dirs);
                Ok(RpcResponse::Ok)
            }
            RpcRequest::SearchWorkspaceFiles(SearchWorkspaceFilesParams { cwd, query, limit }) => {
                let verified = self.validate_workspace_cwd(&cwd)?;
                let hits = tokio::task::spawn_blocking(move || files::search_workspace_files(&verified, &query, limit))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::WorkspaceDirEntries(hits))
            }
            _ => unreachable!("routed exclusively from handle_workspace_rpc"),
        }
    }
}
