//! Workspace RPC handlers for Browser Tabs, Navigation, Profiles, Extensions, Passwords, and Contacts.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_browser_err, map_join_err, map_storage_err, DaemonEngine, RpcCallerContext};
use super::helpers::enrich_browser_extensions;

impl DaemonEngine
{
    pub(super) async fn handle_browser_and_ext_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::BrowserNewTab(BrowserNewTabParams { session_id, url }) => {
                let info = self.browser.new_tab(&session_id, url.as_deref()).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserSelectTab(BrowserTabParams { session_id, tab_id }) => {
                let info = self.browser.select_tab(&session_id, &tab_id).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserCloseTab(BrowserTabParams { session_id, tab_id }) => {
                let info = self.browser.close_tab(&session_id, &tab_id).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserGoBack { session_id } => {
                let info = self.browser.go_history(&session_id, -1).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserGoForward { session_id } => {
                let info = self.browser.go_history(&session_id, 1).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserReload { session_id } => {
                let info = self.browser.reload(&session_id).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserSession(Box::new(info)))
            }
            RpcRequest::BrowserFindInPage(BrowserFindInPageParams { session_id, query, forward }) => {
                let (active_match, total_matches) = self.browser.find_in_page(&session_id, &query, forward).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserFindResult { active_match, total_matches })
            }
            RpcRequest::BrowserSetZoom(BrowserSetZoomParams { session_id, zoom_factor }) => {
                self.browser.set_zoom(&session_id, zoom_factor).await.map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowserPrintToPdf { session_id } => {
                let entry = self.browser.print_to_pdf(&session_id).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserDownload(entry))
            }
            RpcRequest::BrowserCaptureScreenshot(BrowserCaptureScreenshotParams { session_id, full_page }) => {
                let entry = self.browser.capture_screenshot(&session_id, full_page).await.map_err(map_browser_err)?;
                Ok(RpcResponse::BrowserDownload(entry))
            }
            RpcRequest::BrowserListHistory { session_id } => {
                let list = self.browser.list_history(session_id.as_deref());
                Ok(RpcResponse::BrowserHistory(list))
            }
            RpcRequest::BrowserListDownloads => {
                let mgr = self.browser.clone();
                let list = tokio::task::spawn_blocking(move || mgr.list_downloads()).await.map_err(map_join_err)?;
                Ok(RpcResponse::BrowserDownloads(list))
            }
            RpcRequest::BrowserClearData(BrowserClearDataParams {
                session_id,
                scope_id,
                cookies,
                cache,
                history,
            }) => {
                self.browser
                    .clear_data(session_id.as_deref(), scope_id.as_deref(), cookies, cache, history)
                    .await
                    .map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowserOpenHeadedProfile(BrowserOpenHeadedProfileParams { scope_id, initial_url }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "launching native Chrome profile window requires a local host session",
                    ));
                }
                self.browser.open_headed_profile(&scope_id, initial_url.as_deref()).await.map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::ListBrowserProfiles => {
                let mgr = self.browser.clone();
                let list = tokio::task::spawn_blocking(move || mgr.list_profiles_disk_usage()).await.map_err(map_join_err)?;
                Ok(RpcResponse::BrowserProfiles(list))
            }
            RpcRequest::ClearBrowserProfile { scope_id } => {
                let mgr = self.browser.clone();
                tokio::task::spawn_blocking(move || mgr.clear_profile(&scope_id))
                    .await
                    .map_err(map_join_err)?
                    .map_err(map_browser_err)?;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::TestChromiumLaunch => {
                let mgr = self.browser.clone();
                let override_path = self.workspace_settings.lock().ok().and_then(|g| g.chromium_path_override.clone());
                let (found, path, version, detail) = tokio::task::spawn_blocking(move || mgr.probe_chromium(override_path.as_deref()))
                    .await
                    .map_err(map_join_err)?;
                Ok(RpcResponse::ChromiumProbe { found, path, version, detail })
            }
            RpcRequest::ListBrowserExtensions => {
                let raw = self.storage.list_browser_extensions().map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserExtensions(enrich_browser_extensions(raw)))
            }
            RpcRequest::InstallBrowserExtension { source } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "installing browser extensions requires a local host session"));
                }
                let mgr = self.browser.clone();
                let entry = tokio::task::spawn_blocking(move || mgr.install_extension(&source)).await.map_err(map_join_err)??;
                self.storage.upsert_browser_extension(&entry).map_err(map_storage_err)?;
                self.sync_browser_extension_dirs();
                self.browser.close_all_sessions();
                let raw = self.storage.list_browser_extensions().map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserExtensions(enrich_browser_extensions(raw)))
            }
            RpcRequest::ToggleBrowserExtension(ToggleBrowserExtensionParams { extension_id, enabled }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "managing browser extensions requires a local host session"));
                }
                self.storage.toggle_browser_extension(&extension_id, enabled).map_err(map_storage_err)?;
                self.sync_browser_extension_dirs();
                self.browser.close_all_sessions();
                let raw = self.storage.list_browser_extensions().map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserExtensions(enrich_browser_extensions(raw)))
            }
            RpcRequest::RemoveBrowserExtension { extension_id } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "removing browser extensions requires a local host session"));
                }
                if let Some(removed) = self.storage.delete_browser_extension(&extension_id).map_err(map_storage_err)? {
                    self.browser.remove_managed_extension_dir(&removed.path);
                }
                self.sync_browser_extension_dirs();
                self.browser.close_all_sessions();
                let raw = self.storage.list_browser_extensions().map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserExtensions(enrich_browser_extensions(raw)))
            }
            RpcRequest::PackBrowserExtension { source_dir } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "packing browser extensions requires a local host session"));
                }
                let mgr = self.browser.clone();
                let dl = tokio::task::spawn_blocking(move || mgr.pack_extension_dir(&source_dir)).await.map_err(map_join_err)??;
                Ok(RpcResponse::BrowserDownload(dl))
            }
            RpcRequest::UpdateBrowserExtensions => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "updating browser extensions requires a local host session"));
                }
                let current = self.storage.list_browser_extensions().map_err(map_storage_err)?;
                for mut ext in current {
                    if let Some(meta) = crate::browser_runtime::read_extension_manifest_meta(std::path::Path::new(&ext.path)) {
                        ext.name = meta.name;
                        ext.version = meta.version;
                        ext.description = meta.description;
                        ext.options_url = meta.options_page.map(|pg| {
                            if ext.id.len() == 32 && ext.id.bytes().all(|b| (b'a'..=b'p').contains(&b)) {
                                format!("chrome-extension://{}/{pg}", ext.id)
                            } else {
                                pg
                            }
                        });
                        let _ = self.storage.upsert_browser_extension(&ext);
                    }
                }
                self.sync_browser_extension_dirs();
                self.browser.close_all_sessions();
                let raw = self.storage.list_browser_extensions().map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserExtensions(enrich_browser_extensions(raw)))
            }
            RpcRequest::ListBrowserPasswords => Ok(RpcResponse::BrowserPasswords(self.storage.list_browser_passwords().map_err(map_storage_err)?)),
            RpcRequest::SaveBrowserPassword(SaveBrowserPasswordParams { origin, username, password }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "saving browser passwords requires a local host session"));
                }
                if origin.trim().is_empty() || username.trim().is_empty() {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "origin and username are required"));
                }
                let Some(prov) = self.providers.as_ref() else {
                    return Err(RpcError::new(RpcErrorCode::VaultLocked, "secure credential store is not configured"));
                };
                let id = format!("pwd-{}", uuid::Uuid::new_v4());
                prov.save_browser_password_secret(&id, &password)?;
                if let Err(err) = self.storage.save_browser_password(&id, &origin, &username, "") {
                    prov.delete_browser_password_secret(&id);
                    return Err(map_storage_err(err));
                }
                Ok(RpcResponse::BrowserPasswords(self.storage.list_browser_passwords().map_err(map_storage_err)?))
            }
            RpcRequest::DeleteBrowserPassword { id } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "deleting browser passwords requires a local host session"));
                }
                self.storage.delete_browser_password(&id).map_err(map_storage_err)?;
                if let Some(prov) = self.providers.as_ref() {
                    prov.delete_browser_password_secret(&id);
                }
                Ok(RpcResponse::BrowserPasswords(self.storage.list_browser_passwords().map_err(map_storage_err)?))
            }
            RpcRequest::BrowserRevealPassword { id } => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "revealing browser passwords requires a local host session"));
                }
                let Some(prov) = self.providers.as_ref() else {
                    return Err(RpcError::new(RpcErrorCode::VaultLocked, "secure credential store is not configured"));
                };
                let password = prov.get_browser_password_secret(&id)?;
                Ok(RpcResponse::BrowserPasswordSecret { id, password })
            }
            RpcRequest::ListBrowserContacts => Ok(RpcResponse::BrowserContacts(self.storage.list_browser_contacts().map_err(map_storage_err)?)),
            RpcRequest::SaveBrowserContact { contact } => {
                let _ = self.storage.save_browser_contact(contact).map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserContacts(self.storage.list_browser_contacts().map_err(map_storage_err)?))
            }
            RpcRequest::DeleteBrowserContact { id } => {
                self.storage.delete_browser_contact(&id).map_err(map_storage_err)?;
                Ok(RpcResponse::BrowserContacts(self.storage.list_browser_contacts().map_err(map_storage_err)?))
            }
            _ => unreachable!("routed exclusively from handle_workspace_rpc"),
        }
    }
}
