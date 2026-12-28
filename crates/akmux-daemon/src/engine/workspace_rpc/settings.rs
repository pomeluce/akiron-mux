//! Workspace RPC handlers for Host Workspace Settings and Encrypted Push self-test.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_storage_err, DaemonEngine, RpcCallerContext, SETTINGS_KEY_HOST_WORKSPACE};

impl DaemonEngine
{
    pub(super) async fn handle_settings_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::GetHostWorkspaceSettings => {
                let cfg = self.workspace_settings.lock().map(|g| g.clone()).unwrap_or_default();
                Ok(RpcResponse::HostWorkspaceSettings(Box::new(cfg)))
            }
            RpcRequest::SaveHostWorkspaceSettings { mut settings } => {
                let prev_settings = self.workspace_settings.lock().map(|g| g.clone()).unwrap_or_default();
                if caller != RpcCallerContext::Local
                    && (settings.chromium_path_override != prev_settings.chromium_path_override
                        || settings.browser_extensions_dirs != prev_settings.browser_extensions_dirs
                        || settings.browser_proxy_url != prev_settings.browser_proxy_url
                        || settings.general_root_dir != prev_settings.general_root_dir
                        || settings.push_bridge_url != prev_settings.push_bridge_url)
                {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "modifying executable paths, extension directories, session root, or push bridge requires a local host session",
                    ));
                }
                if settings.general_root_dir.trim().is_empty() {
                    settings.general_root_dir = self.host_info.general_root_dir.clone();
                } else {
                    let norm_dir = crate::storage::normalize_path(&settings.general_root_dir);
                    let default_general = crate::storage::normalize_path(&self.host_info.general_root_dir);
                    let home_norm = crate::storage::normalize_path(&self.host_info.home_dir);
                    let is_fs_root = std::path::Path::new(&norm_dir).parent().is_none() || norm_dir == "/";
                    let is_raw_home = !home_norm.is_empty() && home_norm != default_general && norm_dir == home_norm;
                    if is_fs_root || is_raw_home {
                        return Err(RpcError::new(
                            RpcErrorCode::InvalidRequest,
                            "Session Space root directory cannot be filesystem root or $HOME",
                        ));
                    }
                    let overlaps_project = self.storage.list_projects().unwrap_or_default().iter().any(|p| {
                        let pr = crate::storage::normalize_path(&p.root_path);
                        crate::storage::path_is_same_or_descendant(&norm_dir, &pr) || crate::storage::path_is_same_or_descendant(&pr, &norm_dir)
                    });
                    if overlaps_project {
                        return Err(RpcError::new(
                            RpcErrorCode::InvalidRequest,
                            "Session Space root directory cannot overlap a registered Project directory",
                        ));
                    }
                    settings.general_root_dir = norm_dir;
                }
                if let Some(raw_chrom) = settings.chromium_path_override.clone().filter(|s| !s.trim().is_empty()) {
                    let canon = crate::browser::validate_chromium_executable_path(&raw_chrom)?;
                    settings.chromium_path_override = Some(canon.to_string_lossy().into_owned());
                } else {
                    settings.chromium_path_override = None;
                }
                let mut valid_ext_dirs = Vec::new();
                for raw_ext in &settings.browser_extensions_dirs {
                    let canon = crate::browser::validate_extension_dir(raw_ext)?;
                    let s = canon.to_string_lossy().into_owned();
                    if !valid_ext_dirs.contains(&s) {
                        valid_ext_dirs.push(s);
                    }
                }
                settings.browser_extensions_dirs = valid_ext_dirs;
                if let Some(proxy) = settings.browser_proxy_url.clone().filter(|s| !s.trim().is_empty()) {
                    if !crate::browser::validate_browser_proxy_url(&proxy) {
                        return Err(RpcError::new(
                            RpcErrorCode::InvalidRequest,
                            "browser_proxy_url must start with http://, https://, socks5://, or socks5h://",
                        ));
                    }
                    settings.browser_proxy_url = Some(proxy.trim().to_owned());
                } else {
                    settings.browser_proxy_url = None;
                }
                if !akmux_protocol::validate_search_engine_template(&settings.browser_search_engine) {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        "browser_search_engine must be an http(s):// URL template containing `{query}`",
                    ));
                }
                settings.browser_max_instances = settings.browser_max_instances.clamp(1, 6);
                settings.browser_idle_ttl_mins = settings.browser_idle_ttl_mins.clamp(5, 120);
                for origin in &settings.browser_allowed_origins {
                    if !akmux_protocol::validate_origin_url(origin) {
                        return Err(RpcError::new(
                            RpcErrorCode::InvalidRequest,
                            format!("invalid browser preview origin `{origin}`: expected http(s)://host[:port]"),
                        ));
                    }
                }
                if let Some(url) = settings.push_bridge_url.clone().filter(|s| !s.trim().is_empty()) {
                    if !(url.starts_with("http://") || url.starts_with("https://")) || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
                        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "push_bridge_url must be a valid http(s):// URL"));
                    }
                    self.push.set_http_bridge(url);
                } else {
                    self.push.clear_http_bridge();
                }
                self.browser.apply_settings(&settings);
                self.worktrees.apply_settings(&settings);
                let raw = serde_json::to_string(&*settings).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
                self.storage.set_setting_json(SETTINGS_KEY_HOST_WORKSPACE, &raw).map_err(map_storage_err)?;
                if let Ok(mut guard) = self.workspace_settings.lock() {
                    *guard = (*settings).clone();
                }
                self.sync_browser_extension_dirs();
                Ok(RpcResponse::HostWorkspaceSettings(settings))
            }
            RpcRequest::SendTestPush => {
                let targets = self.storage.list_push_targets().unwrap_or_default();
                let attempted = targets.len() as u32;
                let emitted = self.push.notify(
                    &self.storage,
                    self.clock.as_ref(),
                    &self.host_info.host_id,
                    &self.host_info.display_name,
                    PushEventKind::CompletionAttention,
                    "AkironMux Test Notification".into(),
                    Some("End-to-end encrypted push verified".into()),
                    None,
                    None,
                    None,
                );
                let delivered = emitted.len() as u32;
                let detail = if attempted == 0 {
                    "No paired mobile devices have registered a push token yet".into()
                } else {
                    format!("Encrypted test notification queued for {delivered}/{attempted} device(s)")
                };
                Ok(RpcResponse::PushTestResult { attempted, delivered, detail })
            }
            _ => unreachable!("routed exclusively from handle_workspace_rpc"),
        }
    }
}
