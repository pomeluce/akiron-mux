//! RPC handlers for Built-in Browser sessions, Scheduled Tasks, Pairing, Authorized Devices, and Push Tokens.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_browser_err, map_storage_err, DaemonEngine, RpcCallerContext};
use crate::scheduler::compute_next_run_at_tz;

impl DaemonEngine
{
    pub(super) async fn handle_automations_and_browser_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            // ---- Phase 2: Built-in Chromium + CDP Browser ----
            RpcRequest::ListBrowserSessions => Ok(RpcResponse::BrowserSessions(self.browser.list_sessions())),
            RpcRequest::OpenBrowserSession(OpenBrowserSessionParams {
                scope_id,
                initial_url,
                project_id,
                worktree_id,
                thread_id,
            }) => {
                let info = self
                    .browser
                    .open_session(&scope_id, initial_url, project_id, worktree_id, thread_id)
                    .await
                    .map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::CloseBrowserSession { session_id } => {
                self.browser.close_session(&session_id).map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowserNavigate(BrowserNavigateParams { session_id, url }) => {
                let info = self.browser.navigate(&session_id, &url).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserSetTakeover(BrowserSetTakeoverParams { session_id, human_takeover }) => {
                let info = self.browser.set_takeover(&session_id, human_takeover).map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserSetViewport(BrowserSetViewportParams { session_id, viewport }) => {
                let info = self.browser.set_viewport(&session_id, viewport).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserResizeViewport(BrowserResizeViewportParams { session_id, width, height }) => {
                self.browser.resize_viewport(&session_id, width, height).await.map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowserDispatchInput(BrowserDispatchInputParams { session_id, input }) => {
                self.browser.dispatch_input(&session_id, input).await.map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowserPickElement(BrowserPointParams { session_id, x, y }) => {
                let pick = self.browser.pick_element(&session_id, x, y).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserElementPick(Box::new(pick)))
            }
            RpcRequest::BrowserHoverElement(BrowserPointParams { session_id, x, y }) => {
                let hovered = self.browser.hover_element(&session_id, x, y).await.ok().flatten();
                Ok(RpcResponse::BrowserElementHover(hovered.map(Box::new)))
            }
            RpcRequest::BrowserClearHover { session_id } => {
                let _ = self.browser.clear_hover_highlight(&session_id).await;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowserGetDiagnostics { session_id, require_screencast } => {
                let _ = self.browser.sync_cef_tab_metadata(&session_id).await;
                if caller != RpcCallerContext::Local || require_screencast {
                    self.browser.ensure_remote_screencast(&session_id).await;
                }
                let (console_entries, network_errors, latest_frame_base64, active_tab_title, active_tab_url) = self.browser.diagnostics(&session_id).map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserDiagnostics {
                    console_entries,
                    network_errors,
                    latest_frame_base64,
                    active_tab_title,
                    active_tab_url,
                })
            }
            RpcRequest::BrowserOpenLocalProxy(BrowserOpenLocalProxyParams { session_id, target_port }) => {
                let url = self.browser.open_local_proxy(&session_id, target_port).await.map_err(map_browser_err)?;
                Ok(RpcResponse::LocalProxy { url })
            }

            // ---- Phase 2: Enhanced Scheduled Tasks ----
            RpcRequest::ListScheduledTasks => Ok(RpcResponse::ScheduledTasks(self.storage.list_scheduled_tasks().map_err(map_storage_err)?)),
            RpcRequest::SaveScheduledTask { mut task } => {
                if task.enabled {
                    self.require_agent_enabled(task.agent)?;
                    let next = compute_next_run_at_tz(&task.recurrence, self.clock.now_utc(), &task.timezone).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, e))?;
                    task.next_run_at = next.map(|dt| dt.to_rfc3339());
                }
                task.updated_at = self.clock.now_utc().to_rfc3339();
                self.storage.save_scheduled_task(&task).map_err(map_storage_err)?;
                self.publish_automation_inbox();
                Ok(RpcResponse::ScheduledTask(task))
            }
            RpcRequest::DeleteScheduledTask { task_id } => {
                if let Ok(mut rt) = self.scheduler.lock() {
                    rt.queued_followups.remove(&task_id);
                }
                self.storage.delete_scheduled_task(&task_id).map_err(map_storage_err)?;
                self.publish_automation_inbox();
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RunScheduledTaskNow { task_id } => {
                let _ = self.run_scheduled_task_now(&task_id).await?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::ListScheduleRuns(ListScheduleRunsParams { task_id, limit }) => {
                let cap = if limit == 0 { 50 } else { limit.min(200) as usize };
                let mut runs = self.storage.list_schedule_runs(cap).map_err(map_storage_err)?;
                if let Some(tid) = task_id {
                    runs.retain(|r| r.task_id == tid);
                }
                Ok(RpcResponse::ScheduleRuns(runs))
            }
            RpcRequest::ListAutomationInbox => Ok(RpcResponse::AutomationInbox(self.build_automation_inbox())),

            // ---- Phase 3: E2EE Pairing, Authorized Device Revocation & Zero-Plaintext Push ----
            RpcRequest::ListAuthorizedDevices => Ok(RpcResponse::AuthorizedDevices(self.storage.list_authorized_devices().map_err(map_storage_err)?)),
            RpcRequest::RevokeAuthorizedDevice { device_id } => {
                self.storage.revoke_authorized_device(&device_id).map_err(map_storage_err)?;
                self.e2ee_sessions.kick_device(&device_id);
                Ok(RpcResponse::Ok)
            }
            RpcRequest::CreatePairingOffer { relay_url } => {
                let endpoints = self.direct_endpoints();
                let offer = self
                    .pairing
                    .create_offer(
                        crate::e2ee::PairingOfferRequest {
                            host_id: self.host_info.host_id.clone(),
                            host_display_name: self.host_info.display_name.clone(),
                            host_static_pubkey: self.host_keypair.public_key_b64url(),
                            direct_endpoints: endpoints,
                            relay_url,
                            ttl_secs: Some(60),
                        },
                        self.clock.now_utc(),
                    )
                    .map_err(|e| RpcError::new(RpcErrorCode::Internal, e))?;
                let uri = offer
                    .encode_uri()
                    .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("pairing uri encode failed: {e}")))?;
                Ok(RpcResponse::PairingOffer { offer, uri })
            }
            RpcRequest::RegisterDevicePushToken(RegisterDevicePushTokenParams { device_id, push_token }) => {
                if let RpcCallerContext::RemoteDevice { device_id: caller_id } = &caller {
                    if caller_id != &device_id {
                        return Err(RpcError::new(RpcErrorCode::Unauthorized, "remote device may only register push token for itself"));
                    }
                }
                if push_token.trim().is_empty() {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "push_token must not be empty"));
                }
                self.storage.update_device_push_token(&device_id, Some(push_token.trim())).map_err(map_storage_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::UnregisterDevicePushToken { device_id } => {
                if let RpcCallerContext::RemoteDevice { device_id: caller_id } = &caller {
                    if caller_id != &device_id {
                        return Err(RpcError::new(RpcErrorCode::Unauthorized, "remote device may only unregister push token for itself"));
                    }
                }
                self.storage.update_device_push_token(&device_id, None).map_err(map_storage_err)?;
                Ok(RpcResponse::Ok)
            }
            _ => unreachable!("routed exclusively from handle_rpc_inner"),
        }
    }
}
