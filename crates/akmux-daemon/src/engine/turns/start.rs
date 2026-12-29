//! Session startup, scoped MCP server provisioning, external lock checks, and turn dispatch.

use std::sync::Arc;

use akmux_protocol::*;
use tokio::sync::mpsc;

use super::super::{map_storage_err, DaemonEngine};
use crate::browser::BrowserSecurityPolicy;
use crate::drivers::{BoxFuture, DriverError, DriverStartRequest, DriverTurnInput};
use crate::mcp::browser_mcp::{BrowserMcpScope, BrowserMcpServer};
use crate::mcp::workspace_mcp::WorkspaceInspectionMcpServer;
use crate::mcp::LocalMcpHttpServer;
use crate::storage::now_rfc3339;

impl DaemonEngine
{
    pub(in crate::engine) fn try_start_turn_once<'a>(self: &'a Arc<Self>, thread_id: &'a str, input: DriverTurnInput) -> BoxFuture<'a, Result<(), RpcError>>
    {
        Box::pin(async move {
            let thread = self
                .storage
                .get_thread(thread_id)
                .map_err(map_storage_err)?
                .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
            self.require_agent_enabled(thread.summary.agent)?;

            let adapter = self
                .agents
                .get(thread.summary.agent)
                .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("no adapter for {}", thread.summary.agent)))?;

            let target_branch_id = input
                .branch_id
                .clone()
                .or_else(|| self.storage.active_branch_id(thread_id).ok().flatten())
                .unwrap_or_else(|| crate::storage::MAIN_BRANCH_ID.to_owned());
            if let Ok(mut live) = self.live_threads.lock() {
                live.entry(thread_id.to_owned()).or_default().active_branch_id = Some(target_branch_id.clone());
            }

            let existing_session = self.live_threads.lock().ok().and_then(|m| m.get(thread_id).and_then(|st| st.session.clone()));

            let session = match existing_session {
                Some(sess) => sess,
                None => {
                    let driver = adapter.runtime();
                    let (ev_tx, ev_rx) = mpsc::unbounded_channel();
                    self.spawn_driver_event_pump(thread_id.to_owned(), ev_rx);

                    // Provision optional scoped loopback MCP servers (Browser MCP + Workspace Inspection MCP)
                    let mut mcp_endpoints = Vec::new();
                    let policy = self.thread_mcp_policies.lock().ok().and_then(|m| m.get(thread_id).cloned()).unwrap_or_default();
                    let mut spawned_servers = Vec::new();
                    if let Some(ws_scope) = policy.workspace_inspection {
                        if ws_scope.enabled {
                            let handler = Arc::new(
                                WorkspaceInspectionMcpServer::new(self.host_info.host_id.clone(), self.storage.clone(), ws_scope).with_enabled_agents(self.enabled_agents_set()),
                            );
                            if let Ok(srv) = LocalMcpHttpServer::start(handler).await {
                                self.browser.register_internal_port(srv.port());
                                mcp_endpoints.push(srv.endpoint());
                                spawned_servers.push(srv);
                            }
                        }
                    }
                    if policy.enable_browser_mcp {
                        let scope_id = thread
                            .summary
                            .worktree_id
                            .clone()
                            .or_else(|| thread.summary.project_id.clone())
                            .unwrap_or_else(|| thread.summary.id.clone());
                        let ws_cfg = self.workspace_settings.lock().map(|g| g.clone()).unwrap_or_default();
                        let browser_policy = BrowserSecurityPolicy {
                            unattended: policy.unattended_policy.is_some(),
                            allow_eval: ws_cfg.browser_allow_eval,
                            permission_mode: ws_cfg.browser_permission_mode,
                            allowed_origins: ws_cfg.browser_allowed_origins,
                        };
                        let handler = Arc::new(BrowserMcpServer::new(
                            self.browser.clone(),
                            BrowserMcpScope {
                                scope_id,
                                project_id: thread.summary.project_id.clone(),
                                worktree_id: thread.summary.worktree_id.clone(),
                                thread_id: thread.summary.id.clone(),
                                policy: browser_policy,
                            },
                        ));
                        if let Ok(srv) = LocalMcpHttpServer::start(handler).await {
                            self.browser.register_internal_port(srv.port());
                            mcp_endpoints.push(srv.endpoint());
                            spawned_servers.push(srv);
                        }
                    }

                    // Enforce UnattendedPolicy (for scheduled runs) OR interactive Thread ApprovalPermissionMode via AgentAdapter.
                    let (approval_policy, sandbox_mode) = adapter.resolve_permission_policy(thread.permission_mode, policy.unattended_policy);

                    let start_req = DriverStartRequest {
                        cwd: thread.summary.cwd.clone(),
                        model: input.model.clone().or(thread.model.clone()),
                        reasoning_effort: input.reasoning_effort.clone().or(thread.reasoning_effort.clone()),
                        approval_policy,
                        sandbox_mode,
                        mcp_endpoints,
                    };
                    // Materialize native history turns BEFORE flipping `read_only_history = false` so prior history never vanishes (`H3`).
                    if thread.summary.read_only_history && thread.turns.is_empty() {
                        let _ = self.materialize_native_turns(&thread).await;
                    }

                    // Proactively guard against resuming a native session currently open in another CLI/app (`#1`, `#2`).
                    if let Some(native_id) = thread.summary.native_session_id.clone() {
                        let key = NativeSessionKey {
                            host_id: self.host_info.host_id.clone(),
                            agent: thread.summary.agent,
                            native_session_id: native_id.clone(),
                        };
                        let src_opt = self.storage.get_native_history_row(&key).ok().flatten().map(|r| r.source_path);
                        let adapter_for_lock = adapter.clone();
                        let ext_lock =
                            tokio::task::spawn_blocking(move || adapter_for_lock.session_lock().and_then(|lk| lk.detect_external_lock(&native_id, src_opt.as_deref(), true)))
                                .await
                                .ok()
                                .flatten();
                        if let Some(lock) = ext_lock {
                            for srv in spawned_servers {
                                self.browser.unregister_internal_port(srv.port());
                            }
                            if let Ok(mut map) = self.externally_locked_threads.lock() {
                                map.insert(thread_id.to_owned(), lock.app_name.clone());
                            }
                            return Err(RpcError::new(RpcErrorCode::Conflict, format!("Session is already open in another app ({})", lock.app_name))
                                .with_diagnostic(DiagnosticCode::SessionLockedInOtherApp));
                        }
                    }

                    // Resolve resume target via AgentAdapter (e.g. Pi uses `.jsonl` path while Codex/Agy use session ID).
                    let resume_target = thread.summary.native_session_id.clone().map(|nid| {
                        let key = NativeSessionKey {
                            host_id: self.host_info.host_id.clone(),
                            agent: thread.summary.agent,
                            native_session_id: nid.clone(),
                        };
                        let source_path = self.storage.get_native_history_row(&key).ok().flatten().map(|r| r.source_path);
                        adapter.resolve_resume_target(&nid, source_path.as_deref())
                    });
                    let sess_res = match resume_target {
                        Some(native_id) => driver.resume_session(native_id, start_req, ev_tx).await,
                        None => driver.start_session(start_req, ev_tx).await,
                    };
                    let sess = match sess_res {
                        Ok(s) => s,
                        Err(e) => {
                            for srv in spawned_servers {
                                self.browser.unregister_internal_port(srv.port());
                            }
                            let msg = e.to_string();
                            eprintln!("akmuxd: failed starting/resuming {} session for thread {thread_id}: {msg}", thread.summary.agent.key());
                            if matches!(e, DriverError::NotFound(_)) {
                                return Err(RpcError::new(RpcErrorCode::NotFound, msg).with_diagnostic(DiagnosticCode::CliNotFound));
                            }
                            if crate::session_lock::is_external_lock_error(&msg) {
                                if let Ok(mut map) = self.externally_locked_threads.lock() {
                                    map.insert(thread_id.to_owned(), thread.summary.agent.display_name().to_owned());
                                }
                                return Err(RpcError::new(RpcErrorCode::Conflict, msg).with_diagnostic(DiagnosticCode::SessionLockedInOtherApp));
                            }
                            return Err(RpcError::new(RpcErrorCode::Internal, msg));
                        }
                    };

                    if !spawned_servers.is_empty() {
                        self.cleanup_thread_mcp_servers(thread_id);
                        if let Ok(mut servers) = self.active_mcp_servers.lock() {
                            servers.insert(thread_id.to_owned(), spawned_servers);
                        }
                    }

                    if let Some(nid) = sess.native_session_id() {
                        if let Ok(phantoms) = self.storage.bind_thread_native_session(thread_id, &target_branch_id, &nid) {
                            for pid in phantoms {
                                self.events.publish(RpcEvent::ThreadDeleted { thread_id: pid });
                            }
                        }
                    } else if thread.summary.read_only_history {
                        let mut summary = thread.summary.clone();
                        summary.read_only_history = false;
                        summary.updated_at = now_rfc3339();
                        let _ = self.storage.upsert_thread(&summary, thread.model.as_deref(), thread.reasoning_effort.as_deref());
                    }

                    if let Ok(mut live) = self.live_threads.lock() {
                        live.entry(thread_id.to_owned()).or_default().session = Some(sess.clone());
                    }
                    sess
                }
            };

            let cwd_for_snap = std::path::PathBuf::from(thread.summary.cwd.clone());
            let undo_store = self.turn_undo.clone();
            let pre_snapshot = tokio::task::spawn_blocking(move || undo_store.capture_pre_turn(&cwd_for_snap)).await.ok().flatten();

            let user_text = input.display_text.clone().unwrap_or_else(|| input.text.clone());
            let is_compact_cmd = akmux_protocol::extract_compact_instructions(&user_text).is_some() && input.attachments.is_empty() && input.browser_annotations.is_empty();
            let initial_item = if is_compact_cmd {
                CanonicalTimelineItem::ContextCompaction {
                    id: format!("cmp-{}", input.turn_id),
                    status: ToolCallStatus::Running,
                    tokens_before: None,
                    tokens_after: None,
                    error: None,
                }
            } else {
                CanonicalTimelineItem::UserMessage {
                    id: format!("u-{}", input.turn_id),
                    text: user_text.clone(),
                    attachments: input.attachments.clone(),
                    browser_annotations: input.browser_annotations.clone(),
                }
            };
            let turn = Turn {
                id: input.turn_id.clone(),
                parent_turn_id: input.parent_turn_id.clone(),
                branch_info: None,
                status: TurnStatus::Running,
                started_at: now_rfc3339(),
                completed_at: None,
                items: vec![initial_item],
                error: None,
            };
            if let Some(ref bid) = input.branch_id {
                let _ = self.storage.save_turn_on_branch(thread_id, &turn, input.parent_turn_id.as_deref(), bid);
            } else {
                let _ = self.storage.save_turn(thread_id, &turn);
            }
            // Auto-title threads that still have a default placeholder title on first real user prompt.
            let is_placeholder_title = thread.summary.title.trim().is_empty()
                || thread.summary.title.starts_with("New ") && thread.summary.title.ends_with(" Thread")
                || thread.summary.title == "Untitled";
            if is_placeholder_title && !is_compact_cmd {
                if let Some(clean_prompt) = akmux_protocol::sanitize_user_message(&user_text) {
                    let first_line = clean_prompt.lines().find(|l| !l.trim().is_empty()).unwrap_or(&clean_prompt).trim();
                    let derived: String = first_line.chars().take(60).collect();
                    if !derived.is_empty() {
                        if let Ok(mut updated) = self.storage.update_thread_meta(thread_id, Some(derived), None, None) {
                            self.decorate_live_summaries(std::slice::from_mut(&mut updated));
                            self.events.publish(RpcEvent::ThreadUpdated(updated));
                        }
                    }
                }
            }
            if let Ok(mut live) = self.live_threads.lock() {
                let st = live.entry(thread_id.to_owned()).or_default();
                st.attention.on_primary_turn_started();
                st.active_turn = Some(turn.clone());
                st.pre_turn_snapshot = pre_snapshot;
            }
            self.events.publish(RpcEvent::TurnStarted {
                thread_id: thread_id.to_owned(),
                turn,
            });

            let engine_clone = self.clone();
            let tid_clone = thread_id.to_owned();
            let turn_id = input.turn_id.clone();
            tokio::spawn(async move {
                if let Err(err) = session.send_turn(input).await {
                    engine_clone.finish_turn_and_advance(&tid_clone, &turn_id, TurnStatus::Failed, Some(err.to_string())).await;
                }
            });
            Ok(())
        })
    }
}
