//! Lightweight background watcher for external CLI session locks and live CLI transcript updates (`#1`, v3.7).
//!
//! Design invariants:
//! - Holds `Weak<DaemonEngine>` so it exits immediately when the daemon shuts down.
//! - Zero multi-MB polling: probes only `last_viewed_thread` (1 `stat()` + 1 `/proc/locks` lookup every 2s)
//!   and checks root native DB/dir `stat()` fingerprints every 4s before running an incremental scan.
//! - Publishes standard `RpcEvent::ThreadUpdated` / `RpcEvent::ThreadsSnapshotReplaced` events so
//!   Local, WSL, and Remote Desktop clients stay in sync without protocol changes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use akmux_protocol::*;

use super::DaemonEngine;
use crate::history::{file_fingerprint, file_mtime_rfc3339};

#[derive(Clone, Debug)]
pub(crate) struct WatchedThreadState
{
    pub thread_id: ThreadId,
    pub agent: AgentKind,
    pub native_session_id: String,
    pub source_path: Option<PathBuf>,
    pub last_fingerprint: Option<(i64, i64)>,
}

#[derive(Clone, Debug)]
pub(crate) struct WatchedWorkspaceState
{
    pub cwd: String,
    pub open_rel_path: Option<String>,
    pub expanded_dirs: Vec<String>,
    pub last_fingerprint: Option<Vec<(PathBuf, i64, i64)>>,
}

impl DaemonEngine
{
    pub(crate) fn set_watched_workspace(&self, cwd: Option<String>, open_rel_path: Option<String>, expanded_dirs: Vec<String>)
    {
        if let Ok(mut guard) = self.watched_workspace.lock() {
            *guard = cwd.map(|c| {
                let prev_fp = guard.as_ref().filter(|prev| prev.cwd == c).and_then(|prev| prev.last_fingerprint.clone());
                WatchedWorkspaceState {
                    cwd: c,
                    open_rel_path,
                    expanded_dirs: expanded_dirs.into_iter().take(64).collect(),
                    last_fingerprint: prev_fp,
                }
            });
        }
    }

    pub(crate) fn set_watched_thread(&self, state: WatchedThreadState)
    {
        if let Ok(mut guard) = self.watched_thread.lock() {
            *guard = Some(state);
        }
    }

    pub(crate) fn refresh_watched_thread_fingerprint(&self, thread_id: &str, fp: Option<(i64, i64)>)
    {
        if let Ok(mut guard) = self.watched_thread.lock() {
            if let Some(w) = guard.as_mut() {
                if w.thread_id == thread_id {
                    w.last_fingerprint = fp;
                }
            }
        }
    }

    /// Spawns the lightweight background watcher for active-thread external locks & live CLI updates.
    pub fn spawn_native_sync_watcher(self: &Arc<Self>)
    {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            interval.tick().await; // skip immediate tick right after startup scan

            let mut last_root_fp: Option<Vec<(PathBuf, i64, i64)>> = None;
            let mut tick_count: u64 = 0;

            loop {
                interval.tick().await;
                tick_count = tick_count.wrapping_add(1);
                let Some(engine) = weak.upgrade() else {
                    break;
                };

                engine.poll_watched_thread_external_changes().await;
                engine.poll_watched_workspace_changes().await;

                if tick_count.is_multiple_of(2) {
                    let enabled = engine.enabled_agents_set();
                    if !enabled.is_empty() {
                        let watch_roots = engine.agents.watch_roots_for_enabled(&enabled);
                        let next_fp = tokio::task::spawn_blocking(move || compute_roots_fingerprint(&watch_roots)).await.ok();
                        if let Some(fp) = next_fp {
                            let changed = last_root_fp.as_ref().is_some_and(|prev| prev != &fp);
                            last_root_fp = Some(fp);
                            if changed {
                                let scanner = engine.scanner.clone();
                                let storage = engine.storage.clone();
                                let enabled_for_scan = engine.enabled_agents_set();
                                if let Ok(Ok(report)) = tokio::task::spawn_blocking(move || scanner.scan_for_agents(&storage, &enabled_for_scan)).await {
                                    if report.threads_upserted > 0 {
                                        if let Ok(threads) = engine.list_enabled_threads(false) {
                                            engine.events.publish(RpcEvent::ThreadsSnapshotReplaced { threads });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    async fn poll_watched_thread_external_changes(self: &Arc<Self>)
    {
        let Some(watched) = self.watched_thread.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        if !self.is_agent_enabled(watched.agent) {
            return;
        }
        let owned_live = self
            .live_threads
            .lock()
            .ok()
            .is_some_and(|m| m.get(&watched.thread_id).is_some_and(|st| st.session.is_some()));
        if owned_live {
            return;
        }

        let scanner = self.scanner.clone();
        let agent = watched.agent;
        let native_id = watched.native_session_id.clone();
        let known_src = watched.source_path.clone();
        let adapter_for_lock = self.agents.get(agent);

        let probe = tokio::task::spawn_blocking(move || {
            let resolved_src = known_src.filter(|p| p.is_file()).or_else(|| scanner.resolve_native_source_path(agent, &native_id));
            let src_str = resolved_src.as_ref().map(|p| p.to_string_lossy().into_owned());
            let ext_lock = adapter_for_lock.and_then(|a| a.session_lock().and_then(|lk| lk.detect_external_lock(&native_id, src_str.as_deref(), true)));
            let fp = resolved_src.as_deref().and_then(|p| file_fingerprint(p).ok());
            let mtime_rfc = resolved_src.as_deref().and_then(file_mtime_rfc3339);
            (resolved_src, ext_lock, fp, mtime_rfc)
        })
        .await;

        let Ok((resolved_src, ext_lock, next_fp, mtime_rfc)) = probe else {
            return;
        };

        let next_lock_app = ext_lock.map(|l| l.app_name);
        let lock_changed = if let Ok(mut map) = self.externally_locked_threads.lock() {
            let prev = map.get(&watched.thread_id).cloned();
            if prev != next_lock_app {
                match &next_lock_app {
                    Some(app) => {
                        map.insert(watched.thread_id.clone(), app.clone());
                    }
                    None => {
                        map.remove(&watched.thread_id);
                    }
                }
                true
            } else {
                false
            }
        } else {
            false
        };

        let file_changed = next_fp.is_some() && next_fp != watched.last_fingerprint;
        if let Ok(mut guard) = self.watched_thread.lock() {
            if let Some(cur) = guard.as_mut() {
                if cur.thread_id == watched.thread_id {
                    if resolved_src.is_some() {
                        cur.source_path = resolved_src;
                    }
                    if next_fp.is_some() {
                        cur.last_fingerprint = next_fp;
                    }
                }
            }
        }

        if !lock_changed && !file_changed {
            return;
        }

        if let Ok(Some(mut thread)) = self.storage.get_thread(&watched.thread_id) {
            if file_changed {
                if let Some(ts) = mtime_rfc {
                    if ts > thread.summary.updated_at {
                        thread.summary.updated_at = ts;
                        let _ = self.storage.upsert_thread(&thread.summary, None, None);
                    }
                }
            }
            let mut summaries = vec![thread.summary];
            self.decorate_live_summaries(&mut summaries);
            if let Some(summary) = summaries.into_iter().next() {
                self.events.publish(RpcEvent::ThreadUpdated(summary));
            }
        }
    }

    async fn poll_watched_workspace_changes(self: &Arc<Self>)
    {
        let Some(watched) = self.watched_workspace.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let cwd = watched.cwd.clone();
        let open_rel = watched.open_rel_path.clone();
        let expanded = watched.expanded_dirs.clone();
        let next_fp = tokio::task::spawn_blocking(move || compute_workspace_fingerprint(&cwd, open_rel.as_deref(), &expanded))
            .await
            .ok();
        let Some(fp) = next_fp else {
            return;
        };
        let mut changed = false;
        if let Ok(mut guard) = self.watched_workspace.lock() {
            if let Some(cur) = guard.as_mut() {
                if cur.cwd == watched.cwd {
                    changed = cur.last_fingerprint.as_ref().is_some_and(|prev| prev != &fp);
                    cur.last_fingerprint = Some(fp);
                }
            }
        }
        if changed {
            self.events.publish(RpcEvent::WorkspaceFilesChanged { cwd: watched.cwd });
        }
    }
}

fn compute_workspace_fingerprint(cwd: &str, open_rel: Option<&str>, expanded_dirs: &[String]) -> Vec<(PathBuf, i64, i64)>
{
    let root = PathBuf::from(cwd);
    let mut out = Vec::new();
    push_path_fp(&mut out, root.clone());
    // Track Git index/HEAD so status badges auto-refresh after CLI git ops too.
    push_path_fp(&mut out, root.join(".git/index"));
    push_path_fp(&mut out, root.join(".git/HEAD"));
    if let Some(rel) = open_rel.filter(|s| is_safe_relative_watch_path(s)) {
        push_path_fp(&mut out, root.join(rel));
    }
    collect_dir_entries_fp(&root, &mut out);
    for rel_dir in expanded_dirs.iter().take(48) {
        if !is_safe_relative_watch_path(rel_dir) {
            continue;
        }
        let dir = root.join(rel_dir);
        push_path_fp(&mut out, dir.clone());
        collect_dir_entries_fp(&dir, &mut out);
    }
    out
}

fn is_safe_relative_watch_path(rel: &str) -> bool
{
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.starts_with(['/', '\\']) {
        return false;
    }
    let p = Path::new(trimmed);
    !p.is_absolute()
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)))
}

fn collect_dir_entries_fp(dir: &Path, out: &mut Vec<(PathBuf, i64, i64)>)
{
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = rd.flatten().take(128).map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        push_path_fp(out, p);
    }
}

fn push_path_fp(out: &mut Vec<(PathBuf, i64, i64)>, path: PathBuf)
{
    if let Ok((m, s)) = file_fingerprint(&path) {
        out.push((path, m, s));
    }
}

fn compute_roots_fingerprint(watch_roots: &[PathBuf]) -> Vec<(PathBuf, i64, i64)>
{
    let mut out = Vec::new();
    for path in watch_roots {
        push_path_fp(&mut out, path.clone());
        if path.is_dir() {
            collect_shallow_dir_fps(path, &mut out);
        }
    }
    out
}

fn collect_shallow_dir_fps(dir: &Path, out: &mut Vec<(PathBuf, i64, i64)>)
{
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(32).collect();
    dirs.sort();
    for path in dirs {
        push_path_fp(out, path);
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn compute_roots_fingerprint_tracks_file_and_shallow_subdir_changes()
    {
        let dir = tempfile::tempdir().unwrap();
        let state_file = dir.path().join("state.sqlite");
        let sessions_dir = dir.path().join("sessions");
        let missing = dir.path().join("does-not-exist");
        std::fs::write(&state_file, b"v1").unwrap();
        std::fs::create_dir_all(sessions_dir.join("2026")).unwrap();

        let roots = vec![state_file.clone(), sessions_dir.clone(), missing];
        let fp1 = compute_roots_fingerprint(&roots);
        assert_eq!(fp1.len(), 3, "must fingerprint existing file, root dir, and 1 shallow subdir");

        std::fs::write(&state_file, b"v2-longer-content").unwrap();
        let fp2 = compute_roots_fingerprint(&roots);
        assert_ne!(fp1, fp2, "file content size change must alter root fingerprint");
    }

    #[test]
    fn compute_workspace_fingerprint_detects_open_file_and_expanded_dir_changes()
    {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("src");
        std::fs::create_dir_all(&sub).unwrap();
        let open_file = sub.join("lib.rs");
        std::fs::write(&open_file, b"pub fn a() {}").unwrap();

        let cwd = dir.path().to_string_lossy().to_string();
        let expanded = vec!["src".to_owned()];
        let fp1 = compute_workspace_fingerprint(&cwd, Some("src/lib.rs"), &expanded);

        // Modifying the open file changes workspace fingerprint.
        std::fs::write(&open_file, b"pub fn a() {}\npub fn b() {}").unwrap();
        let fp2 = compute_workspace_fingerprint(&cwd, Some("src/lib.rs"), &expanded);
        assert_ne!(fp1, fp2);

        // Adding a new file inside an expanded directory changes workspace fingerprint.
        std::fs::write(sub.join("extra.rs"), b"pub fn c() {}").unwrap();
        let fp3 = compute_workspace_fingerprint(&cwd, Some("src/lib.rs"), &expanded);
        assert_ne!(fp2, fp3);
    }
}
