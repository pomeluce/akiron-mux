//! Shared runtime state queries, native turn hydration, live thread decoration, and cleanup helpers.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::{map_join_err, map_storage_err, DaemonEngine};
use crate::storage::now_rfc3339;

impl DaemonEngine
{
    /// Collects all registered project roots (plus an optional validated cwd) so `SkillManager`
    /// can strictly confine reads/writes/deletes while supporting Project-scope skills (`H1`).
    pub(crate) fn registered_skill_cwds(&self, extra_cwd: Option<&std::path::Path>) -> Vec<PathBuf>
    {
        let mut out: Vec<PathBuf> = self.storage.list_projects().unwrap_or_default().into_iter().map(|p| PathBuf::from(p.root_path)).collect();
        if let Some(c) = extra_cwd {
            let pb = c.to_path_buf();
            if !out.contains(&pb) {
                out.push(pb);
            }
        }
        out
    }

    /// Loads read-only native history turns on demand and persists them into SQLite
    /// before resuming or forking so historical turns are never erased (`H3`).
    pub(crate) async fn materialize_native_turns(self: &Arc<Self>, thread: &Thread) -> Result<Vec<Turn>, RpcError>
    {
        if !thread.turns.is_empty() {
            return Ok(thread.turns.clone());
        }
        if !thread.summary.read_only_history {
            return Ok(Vec::new());
        }
        let Some(native_id) = &thread.summary.native_session_id else {
            return Ok(Vec::new());
        };
        let key = NativeSessionKey {
            host_id: self.host_info.host_id.clone(),
            agent: thread.summary.agent,
            native_session_id: native_id.clone(),
        };
        let Some(row) = self.storage.get_native_history_row(&key).map_err(map_storage_err)? else {
            return Ok(Vec::new());
        };
        let scanner = self.scanner.clone();
        let agent = thread.summary.agent;
        let path = PathBuf::from(row.source_path);
        let mut turns = tokio::task::spawn_blocking(move || scanner.load_native_turns(agent, &path)).await.map_err(map_join_err)?;
        crate::storage::scope_native_turns_for_thread(&thread.summary.id, &mut turns);
        for turn in &turns {
            let _ = self.storage.save_turn(&thread.summary.id, turn);
        }
        Ok(turns)
    }

    pub fn active_turn_counts_by_agent(&self) -> HashMap<AgentKind, u32>
    {
        let threads = self.storage.list_threads(true).unwrap_or_default();
        let mut counts = HashMap::new();
        let Ok(live) = self.live_threads.lock() else {
            return counts;
        };
        for t in &threads {
            if live.get(&t.id).is_some_and(|st| st.attention.has_active_turn()) {
                *counts.entry(t.agent).or_insert(0) += 1;
            }
        }
        counts
    }

    pub fn active_turn_count_for_agent(&self, agent: AgentKind) -> u32
    {
        self.active_turn_counts_by_agent().get(&agent).copied().unwrap_or(0)
    }

    pub(crate) fn decorate_live_summaries(&self, summaries: &mut [ThreadSummary])
    {
        // Always read schedule summaries before acquiring `live_threads` to keep lock ordering strictly acyclic.
        let schedule_map = self.storage.list_thread_schedule_summaries().unwrap_or_default();
        let Ok(live) = self.live_threads.lock() else {
            return;
        };
        for s in summaries {
            if let Some(st) = live.get(&s.id) {
                s.is_live = st.session.is_some();
                s.attention = st.attention.state();
                s.pending_interaction = st.attention.pending_interaction();
                s.active_turn_status = st.active_turn.as_ref().map(|t| t.status);
            }
            if let Some((count, next_run)) = schedule_map.get(&s.id) {
                s.scheduled_task_count = *count;
                s.next_schedule_run_at = next_run.clone();
            } else {
                s.scheduled_task_count = 0;
                s.next_schedule_run_at = None;
            }
        }
    }

    /// Unified per-thread runtime teardown: closes live driver session, unregisters & drops
    /// scoped MCP servers, and optionally clears thread MCP policy (`A4`).
    pub(crate) async fn teardown_thread_runtime(&self, thread_id: &str, clear_policy: bool)
    {
        let session = self.live_threads.lock().ok().and_then(|mut m| m.remove(thread_id)).and_then(|s| s.session);
        if let Some(sess) = session {
            let _ = sess.close().await;
        }
        self.cleanup_thread_mcp_servers(thread_id);
        if clear_policy {
            if let Ok(mut policies) = self.thread_mcp_policies.lock() {
                policies.remove(thread_id);
            }
        }
    }

    /// Persists a turn and logs any SQLite error instead of silently discarding it (`L10`).
    pub(crate) fn save_turn_logged(&self, thread_id: &str, turn: &Turn)
    {
        if let Err(err) = self.storage.save_turn(thread_id, turn) {
            eprintln!("akmuxd: failed to persist turn {} on thread {thread_id}: {err}", turn.id);
        }
    }

    pub(crate) fn cleanup_all_mcp_servers(&self)
    {
        let all: Vec<Vec<crate::mcp::LocalMcpHttpServer>> = self.active_mcp_servers.lock().ok().map(|mut m| m.drain().map(|(_, v)| v).collect()).unwrap_or_default();
        for servers in all {
            for srv in servers {
                self.browser.unregister_internal_port(srv.port());
                drop(srv);
            }
        }
    }

    pub(crate) fn cleanup_thread_mcp_servers(&self, thread_id: &str)
    {
        let removed = self.active_mcp_servers.lock().ok().and_then(|mut m| m.remove(thread_id));
        if let Some(servers) = removed {
            for srv in servers {
                self.browser.unregister_internal_port(srv.port());
                drop(srv);
            }
        }
    }

    pub(crate) fn pause_orphan_schedules_for_thread(&self, thread_id: &str, reason: &str)
    {
        let mut paused_any = false;
        if let Ok(tasks) = self.storage.list_scheduled_tasks() {
            for mut task in tasks {
                let bound = matches!(
                    &task.target,
                    ScheduleExecutionTarget::ThreadBound { thread_id: tid, .. } if tid == thread_id
                );
                if bound && task.enabled {
                    task.enabled = false;
                    task.paused_reason = Some(reason.to_owned());
                    task.updated_at = now_rfc3339();
                    let _ = self.storage.save_scheduled_task(&task);
                    paused_any = true;
                }
            }
        }
        if paused_any {
            self.publish_automation_inbox();
        }
    }
}
