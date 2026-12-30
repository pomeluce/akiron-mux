//! RPC handlers for Host info/browsing, Event subscriptions, Session Groups, and Projects.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use akmux_protocol::*;

use super::super::{map_join_err, map_storage_err, DaemonEngine, RpcCallerContext};
use crate::storage::now_rfc3339;

type RepoStatusCache = HashMap<String, (Option<String>, bool, Instant)>;

fn cached_repo_status(wt_mgr: &crate::worktree::GitWorktreeManager, root_path: &str) -> (Option<String>, bool)
{
    static CACHE: OnceLock<Mutex<RepoStatusCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((branch, dirty, ts)) = guard.get(root_path) {
            if ts.elapsed() < Duration::from_secs(5) {
                return (branch.clone(), *dirty);
            }
        }
    }
    let res = wt_mgr.inspect_repo_status(std::path::Path::new(root_path));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(root_path.to_owned(), (res.0.clone(), res.1, Instant::now()));
    }
    res
}

impl DaemonEngine
{
    pub(super) async fn handle_host_and_projects_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::HostPing => Ok(RpcResponse::Pong { server_time: now_rfc3339() }),
            RpcRequest::HostGetInfo => Ok(RpcResponse::HostInfo(Box::new(self.host_info()))),
            RpcRequest::DaemonShutdown => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "daemon shutdown requires a local host session"));
                }
                let eng = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                    eng.shutdown_gracefully().await;
                });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::BrowseHostDirectories(BrowseHostDirectoriesParams { path, include_hidden }) => {
                let home = self.home_dir.clone();
                let (current_path, parent_path, entries) = tokio::task::spawn_blocking(move || crate::files::browse_host_directories(path.as_deref(), &home, include_hidden))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::HostDirectoryListing {
                    current_path,
                    parent_path,
                    entries,
                })
            }
            RpcRequest::BrowseHostFiles(BrowseHostFilesParams { path, include_hidden, extensions }) => {
                let home = self.home_dir.clone();
                let (current_path, parent_path, entries) =
                    tokio::task::spawn_blocking(move || crate::files::browse_host_files(path.as_deref(), &home, include_hidden, &extensions))
                        .await
                        .map_err(map_join_err)??;
                Ok(RpcResponse::HostDirectoryListing {
                    current_path,
                    parent_path,
                    entries,
                })
            }
            RpcRequest::SubscribeEvents { since_seq } => {
                let (current_seq, missed_events, snapshot_required) = self.events.catch_up(since_seq);
                Ok(RpcResponse::EventSubscription {
                    current_seq,
                    missed_events,
                    snapshot_required,
                })
            }

            // ---- Session Groups ----
            RpcRequest::ListSessionGroups => Ok(RpcResponse::SessionGroups(self.storage.list_session_groups().map_err(map_storage_err)?)),
            RpcRequest::CreateSessionGroup { name } => {
                let grp = self.storage.create_session_group(&name).map_err(map_storage_err)?;
                let groups = self.storage.list_session_groups().map_err(map_storage_err)?;
                self.events.publish(RpcEvent::SessionGroupsUpdated { groups });
                Ok(RpcResponse::SessionGroup(grp))
            }
            RpcRequest::UpdateSessionGroup(UpdateSessionGroupParams { id, name, collapsed, sort_order }) => {
                let grp = self.storage.update_session_group(&id, name, collapsed, sort_order).map_err(map_storage_err)?;
                let groups = self.storage.list_session_groups().map_err(map_storage_err)?;
                self.events.publish(RpcEvent::SessionGroupsUpdated { groups });
                Ok(RpcResponse::SessionGroup(grp))
            }
            RpcRequest::DeleteSessionGroup { id } => {
                self.storage.delete_session_group(&id).map_err(map_storage_err)?;
                let groups = self.storage.list_session_groups().map_err(map_storage_err)?;
                self.events.publish(RpcEvent::SessionGroupsUpdated { groups });
                Ok(RpcResponse::Ok)
            }

            // ---- Projects ----
            RpcRequest::ListProjects => {
                let mut projects = self.storage.list_projects().map_err(map_storage_err)?;
                let wt_mgr = self.worktrees.clone();
                projects = tokio::task::spawn_blocking(move || {
                    std::thread::scope(|s| {
                        let handles: Vec<_> = projects
                            .iter()
                            .map(|p| {
                                let root = p.root_path.clone();
                                let mgr = wt_mgr.clone();
                                s.spawn(move || cached_repo_status(&mgr, &root))
                            })
                            .collect();
                        for (p, h) in projects.iter_mut().zip(handles) {
                            if let Ok((branch, dirty)) = h.join() {
                                p.current_branch = branch;
                                p.is_dirty = dirty;
                            }
                        }
                    });
                    projects
                })
                .await
                .map_err(map_join_err)?;
                Ok(RpcResponse::Projects(projects))
            }
            RpcRequest::RegisterProject(RegisterProjectParams { root_path, alias }) => {
                let general_root = self.host_info().general_root_dir;
                let proj = self.storage.register_project(&root_path, alias, &general_root).map_err(map_storage_err)?;
                let reclassified = self.storage.reclassify_discovered_and_orphaned_threads(&general_root).map_err(map_storage_err)?;
                self.run_native_history_scan_blocking().await?;
                let projects = self.storage.list_projects().map_err(map_storage_err)?;
                self.events.publish(RpcEvent::ProjectsUpdated { projects });
                for summary in reclassified {
                    self.events.publish(RpcEvent::ThreadUpdated(summary));
                }
                Ok(RpcResponse::Project(proj))
            }
            RpcRequest::UpdateProject(UpdateProjectParams { id, alias, pinned, setup_hook }) => {
                let proj = self.storage.update_project(&id, alias, pinned, setup_hook).map_err(map_storage_err)?;
                let projects = self.storage.list_projects().map_err(map_storage_err)?;
                self.events.publish(RpcEvent::ProjectsUpdated { projects });
                Ok(RpcResponse::Project(proj))
            }
            RpcRequest::RemoveProject { id } => {
                let demoted_threads = self.storage.remove_project(&id).map_err(map_storage_err)?;
                let mut paused_any = false;
                if let Ok(tasks) = self.storage.list_scheduled_tasks() {
                    for mut task in tasks {
                        let is_orphan = matches!(
                            &task.target,
                            ScheduleExecutionTarget::FreshRun { project_id: Some(pid), .. } if pid == &id
                        );
                        if is_orphan && task.enabled {
                            task.enabled = false;
                            task.paused_reason = Some("Associated project was removed".into());
                            task.updated_at = now_rfc3339();
                            let _ = self.storage.save_scheduled_task(&task);
                            paused_any = true;
                        }
                    }
                }
                if paused_any {
                    self.publish_automation_inbox();
                }
                let projects = self.storage.list_projects().map_err(map_storage_err)?;
                self.events.publish(RpcEvent::ProjectsUpdated { projects });
                for summary in demoted_threads {
                    self.events.publish(RpcEvent::ThreadUpdated(summary));
                }
                Ok(RpcResponse::Ok)
            }
            _ => unreachable!("routed exclusively from handle_rpc_inner"),
        }
    }
}
