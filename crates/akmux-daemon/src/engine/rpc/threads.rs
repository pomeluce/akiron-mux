//! RPC handlers for Thread lifecycle mutations and Native History scanning/restoration.

use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_join_err, map_storage_err, map_worktree_err, DaemonEngine};
use crate::storage::{normalize_path, now_rfc3339};

impl DaemonEngine
{
    pub(super) async fn handle_threads_rpc(self: &Arc<Self>, req: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::ListThreads { include_archived } => Ok(RpcResponse::Threads(self.list_enabled_threads(include_archived)?)),
            RpcRequest::GetThread { thread_id } => self.handle_get_thread_rpc(thread_id).await,
            RpcRequest::CreateThread(params) => {
                let CreateThreadParams {
                    agent,
                    title,
                    space,
                    group_id,
                    project_id,
                    create_subdir,
                    use_worktree,
                    worktree_branch,
                    model,
                    reasoning_effort,
                    permission_mode,
                } = *params;
                self.require_agent_enabled(agent)?;
                let thread_id = format!("thr-{}", uuid::Uuid::new_v4());
                let (cwd, resolved_project, resolved_worktree) = match space {
                    ThreadSpace::Project => {
                        let pid = project_id
                            .clone()
                            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "project_id required for Project Space thread"))?;
                        let proj = self
                            .storage
                            .list_projects()
                            .map_err(map_storage_err)?
                            .into_iter()
                            .find(|p| p.id == pid)
                            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("project {pid}")))?;
                        if use_worktree {
                            let existing = self.storage.list_worktrees(None).map_err(map_storage_err)?;
                            let wt_mgr = self.worktrees.clone();
                            let proj_clone = proj.clone();
                            let branch_clone = worktree_branch.clone();
                            let wt = tokio::task::spawn_blocking(move || wt_mgr.create_worktree(&proj_clone, branch_clone.as_deref(), &existing))
                                .await
                                .map_err(map_join_err)?
                                .map_err(map_worktree_err)?;
                            self.storage.insert_worktree(&wt).map_err(map_storage_err)?;
                            (wt.path, Some(pid), Some(wt.id))
                        } else {
                            (proj.root_path, Some(pid), None)
                        }
                    }
                    _ => {
                        let base = PathBuf::from(self.host_info().general_root_dir);
                        #[cfg(unix)]
                        let base_new = !base.exists();
                        std::fs::create_dir_all(&base).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to create session root directory: {e}")))?;
                        #[cfg(unix)]
                        if base_new {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
                        }
                        // Isolate every Session Space conversation into its own dated subdirectory
                        // so scripts and generated documents stay cleanly separated (`#11`, `P1-8`).
                        let _ = create_subdir;
                        let date_prefix = chrono::Utc::now().format("%Y%m%d");
                        let short_id = thread_id
                            .strip_prefix("thr-")
                            .unwrap_or(&thread_id)
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric())
                            .take(8)
                            .collect::<String>();
                        let dir = base.join(format!("{date_prefix}-{short_id}"));
                        #[cfg(unix)]
                        let newly_created = !dir.exists();
                        std::fs::create_dir_all(&dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to create isolated session directory: {e}")))?;
                        #[cfg(unix)]
                        if newly_created {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                        }
                        (normalize_path(&dir.to_string_lossy()), None, None)
                    }
                };
                let summary = ThreadSummary {
                    id: thread_id,
                    host_id: self.host_info.host_id.clone(),
                    agent,
                    native_session_id: None,
                    title: title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| format!("New {} Thread", agent.display_name())),
                    cwd,
                    space,
                    group_id: if space == ThreadSpace::Session { group_id } else { None },
                    project_id: resolved_project,
                    worktree_id: resolved_worktree,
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
                    updated_at: now_rfc3339(),
                };
                self.storage
                    .upsert_thread(&summary, model.as_deref(), reasoning_effort.as_deref())
                    .map_err(map_storage_err)?;
                let effective_perm = permission_mode.unwrap_or_else(|| {
                    self.workspace_settings
                        .lock()
                        .map(|g| g.default_permission_mode)
                        .unwrap_or(ApprovalPermissionMode::AutoEdit)
                });
                let _ = self.storage.set_thread_permission_mode(&summary.id, effective_perm);
                self.events.publish(RpcEvent::ThreadUpdated(summary.clone()));
                Ok(RpcResponse::Thread(Box::new(Thread {
                    summary,
                    model,
                    reasoning_effort,
                    permission_mode: effective_perm,
                    turns: Vec::new(),
                    queued_turn_count: 0,
                    queued_turns: Vec::new(),
                    last_event_seq: self.events.current_seq(),
                    context_usage: None,
                    locked_in_other_app: false,
                    locked_by_app: None,
                })))
            }
            RpcRequest::MoveThreadToGroup(MoveThreadToGroupParams { thread_id, group_id }) => {
                let mut summary = self.storage.move_thread_to_group(&thread_id, group_id.as_deref()).map_err(map_storage_err)?;
                self.decorate_live_summaries(std::slice::from_mut(&mut summary));
                let effective_perm = self
                    .storage
                    .get_thread(&thread_id)
                    .ok()
                    .flatten()
                    .map(|t| t.permission_mode)
                    .unwrap_or(ApprovalPermissionMode::AutoEdit);
                self.events.publish(RpcEvent::ThreadUpdated(summary.clone()));
                Ok(RpcResponse::Thread(Box::new(Thread {
                    summary,
                    model: None,
                    reasoning_effort: None,
                    permission_mode: effective_perm,
                    turns: Vec::new(),
                    queued_turn_count: 0,
                    queued_turns: Vec::new(),
                    last_event_seq: self.events.current_seq(),
                    context_usage: None,
                    locked_in_other_app: false,
                    locked_by_app: None,
                })))
            }
            RpcRequest::PromoteDiscoveredToProject(PromoteDiscoveredParams { thread_id, alias }) => {
                let thread = self
                    .storage
                    .get_thread(&thread_id)
                    .map_err(map_storage_err)?
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
                self.require_agent_enabled(thread.summary.agent)?;
                let proj = self
                    .storage
                    .register_project(&thread.summary.cwd, alias, &self.host_info().general_root_dir)
                    .map_err(map_storage_err)?;
                let mut updated = thread.summary;
                updated.space = ThreadSpace::Project;
                updated.project_id = Some(proj.id.clone());
                updated.group_id = None;
                updated.updated_at = now_rfc3339();
                self.storage
                    .upsert_thread(&updated, thread.model.as_deref(), thread.reasoning_effort.as_deref())
                    .map_err(map_storage_err)?;
                let projects = self.storage.list_projects().map_err(map_storage_err)?;
                self.decorate_live_summaries(std::slice::from_mut(&mut updated));
                self.events.publish(RpcEvent::ProjectsUpdated { projects });
                self.events.publish(RpcEvent::ThreadUpdated(updated));
                Ok(RpcResponse::Project(proj))
            }
            RpcRequest::UpdateThreadMeta(params) => {
                let UpdateThreadMetaParams {
                    thread_id,
                    title,
                    pinned,
                    archived,
                    permission_mode,
                    model,
                    reasoning_effort,
                } = *params;
                let existing_before = self.storage.get_thread(&thread_id).ok().flatten();
                if let Some(perm) = permission_mode {
                    let _ = self.storage.set_thread_permission_mode(&thread_id, perm);
                    if let Some(ref existing) = existing_before {
                        let agent = existing.summary.agent;
                        let unattended = self.thread_mcp_policies.lock().ok().and_then(|m| m.get(&thread_id).and_then(|p| p.unattended_policy));
                        let (ap, sb) = self.agents.resolve_permission_policy(agent, perm, unattended);
                        let (live_session, is_running) = self
                            .live_threads
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&thread_id).map(|st| (st.session.clone(), st.active_turn.is_some())))
                            .unwrap_or((None, false));
                        if let Some(sess) = live_session {
                            if matches!(
                                sess.set_permission_mode(perm, ap, sb).await,
                                Ok(crate::drivers::SessionReconfigureOutcome::RestartAfterTurn)
                            ) {
                                if is_running {
                                    if let Ok(mut live) = self.live_threads.lock() {
                                        if let Some(st) = live.get_mut(&thread_id) {
                                            st.restart_session_after_turn = true;
                                        }
                                    }
                                } else {
                                    if let Ok(mut live) = self.live_threads.lock() {
                                        if let Some(st) = live.get_mut(&thread_id) {
                                            st.session = None;
                                        }
                                    }
                                    let _ = sess.close().await;
                                }
                            }
                        }
                    }
                }
                if model.is_some() || reasoning_effort.is_some() {
                    if let Some(existing) = existing_before.as_ref() {
                        let adapter = self.agents.get(existing.summary.agent);
                        if let Some(ad) = adapter.filter(|a| a.global_model().is_some()) {
                            let target_model = model.clone().or(existing.model.clone()).unwrap_or_else(|| "gemini-4-neon".into());
                            let target_effort = reasoning_effort.clone().or(existing.reasoning_effort.clone());
                            let cfg_opt = tokio::task::spawn_blocking(move || match ad.global_model() {
                                Some(gm) => gm.write_global_config(&target_model, target_effort.as_deref(), None, None).map(Some),
                                None => Ok(None),
                            })
                            .await
                            .map_err(map_join_err)??;
                            if let Some(cfg) = cfg_opt {
                                self.invalidate_idle_global_model_sessions().await;
                                self.events.publish(RpcEvent::AntigravityModelConfigUpdated { config: cfg });
                            }
                        } else {
                            // When `model` is explicitly updated, replace `reasoning_effort` with the caller's selection
                            // (including `None`) so stale tiers from the previous model never linger (`P1-2`).
                            let next_effort = if model.is_some() {
                                reasoning_effort
                            } else {
                                reasoning_effort.or_else(|| existing.reasoning_effort.clone())
                            };
                            let next_model = model.or_else(|| existing.model.clone());
                            let _ = self.storage.set_thread_model_exact(&thread_id, next_model.as_deref(), next_effort.as_deref());
                        }
                    }
                }
                let clean_rename = title.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
                let mut summary = self.storage.update_thread_meta(&thread_id, title, pinned, archived).map_err(map_storage_err)?;
                if let Some(new_title) = clean_rename {
                    let live_session = self.live_threads.lock().ok().and_then(|m| m.get(&thread_id).and_then(|st| st.session.clone()));
                    if let Some(sess) = live_session {
                        let _ = sess.rename_session(&new_title).await;
                    }
                    if let Some(native_id) = summary.native_session_id.clone() {
                        let key = NativeSessionKey {
                            host_id: self.host_info.host_id.clone(),
                            agent: summary.agent,
                            native_session_id: native_id.clone(),
                        };
                        let _ = self.storage.update_native_history_title(&key, &new_title);
                        let source_path = self.storage.get_native_history_row(&key).ok().flatten().map(|r| r.source_path);
                        let title_for_disk = new_title.clone();
                        if let Some(adapter) = self.agents.get(summary.agent) {
                            let _ = tokio::task::spawn_blocking(move || {
                                if let Some(hist) = adapter.history() {
                                    let _ = hist.rename_session(&native_id, &title_for_disk, source_path.as_deref());
                                }
                            })
                            .await;
                        }
                    }
                }
                if let Some(next_archived) = archived {
                    if next_archived {
                        if let Some(session) = self.live_threads.lock().ok().and_then(|mut m| m.remove(&thread_id)).and_then(|s| s.session) {
                            let _ = session.close().await;
                        }
                        self.cleanup_thread_mcp_servers(&thread_id);
                        self.pause_orphan_schedules_for_thread(&thread_id, "Bound thread was archived");
                    }
                    let all_native_ids = self.storage.list_thread_native_session_ids(&thread_id).unwrap_or_default();
                    for native_id in all_native_ids {
                        let key = NativeSessionKey {
                            host_id: self.host_info.host_id.clone(),
                            agent: summary.agent,
                            native_session_id: native_id.clone(),
                        };
                        if let Some(adapter) = self.agents.get(summary.agent) {
                            let native_synced = tokio::task::spawn_blocking(move || match adapter.history() {
                                Some(hist) => hist.archive_session(&native_id, next_archived).unwrap_or(false),
                                None => false,
                            })
                            .await
                            .unwrap_or(false);
                            if native_synced {
                                let _ = self.storage.update_native_history_archived(&key, next_archived);
                            }
                        }
                    }
                }
                self.decorate_live_summaries(std::slice::from_mut(&mut summary));
                self.events.publish(RpcEvent::ThreadUpdated(summary));
                Ok(RpcResponse::Ok)
            }
            RpcRequest::UpdateThreadMcpPolicy(UpdateThreadMcpPolicyParams {
                thread_id,
                workspace_inspection,
                enable_browser_mcp,
            }) => {
                let mut policies = self
                    .thread_mcp_policies
                    .lock()
                    .map_err(|_| RpcError::new(RpcErrorCode::Internal, "mcp policy lock poisoned"))?;
                let entry = policies.entry(thread_id).or_default();
                if let Some(ws) = workspace_inspection {
                    entry.workspace_inspection = Some(ws);
                }
                if let Some(enable) = enable_browser_mcp {
                    entry.enable_browser_mcp = enable;
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::DeleteThread(DeleteThreadParams { thread_id, delete_native }) => {
                let thread_snapshot = self.storage.get_thread(&thread_id).ok().flatten();
                let mut native_keys_to_drop: Vec<NativeSessionKey> = Vec::new();
                if delete_native {
                    if let Some(thr) = &thread_snapshot {
                        let agent = thr.summary.agent;
                        let all_native_ids = self.storage.list_thread_native_session_ids(&thread_id).unwrap_or_default();
                        for native_id in all_native_ids {
                            let key = NativeSessionKey {
                                host_id: self.host_info.host_id.clone(),
                                agent,
                                native_session_id: native_id.clone(),
                            };
                            let source_path = self
                                .storage
                                .get_native_history_row(&key)
                                .ok()
                                .flatten()
                                .map(|r| r.source_path)
                                .or_else(|| self.scanner.resolve_native_source_path(agent, &native_id).map(|p| p.to_string_lossy().into_owned()));
                            if let Some(adapter) = self.agents.get(agent) {
                                // Run native deletion across every branch BEFORE tearing down live sessions/schedules (`P1-5`).
                                tokio::task::spawn_blocking(move || match adapter.history() {
                                    Some(hist) => hist.delete_session(&native_id, source_path.as_deref()),
                                    None => Ok(()),
                                })
                                .await
                                .map_err(map_join_err)??;
                            }
                            native_keys_to_drop.push(key);
                        }
                    }
                }
                if let Some(session) = self.live_threads.lock().ok().and_then(|mut m| m.remove(&thread_id)).and_then(|s| s.session) {
                    let _ = session.close().await;
                }
                self.cleanup_thread_mcp_servers(&thread_id);
                if let Ok(mut policies) = self.thread_mcp_policies.lock() {
                    policies.remove(&thread_id);
                }
                self.pause_orphan_schedules_for_thread(&thread_id, "Bound thread was deleted");
                if delete_native {
                    for key in native_keys_to_drop {
                        let _ = self.storage.delete_native_history_row(&key);
                    }
                    self.storage.delete_thread_permanently(&thread_id).map_err(map_storage_err)?;
                } else {
                    self.storage.delete_thread_with_tombstone(&thread_id).map_err(map_storage_err)?;
                }
                self.events.publish(RpcEvent::ThreadDeleted { thread_id });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RestoreHiddenNativeSessions => {
                self.storage.clear_hidden_native_sessions(&self.host_info.host_id).map_err(map_storage_err)?;
                self.run_native_history_scan_blocking().await?;
                let threads = self.list_enabled_threads(false)?;
                self.events.publish(RpcEvent::ThreadsSnapshotReplaced { threads: threads.clone() });
                Ok(RpcResponse::Threads(threads))
            }
            RpcRequest::ScanNativeHistory => {
                self.run_native_history_scan_blocking().await?;
                let threads = self.list_enabled_threads(false)?;
                self.events.publish(RpcEvent::ThreadsSnapshotReplaced { threads: threads.clone() });
                Ok(RpcResponse::Threads(threads))
            }
            _ => unreachable!("routed exclusively from handle_rpc_inner"),
        }
    }
}
