//! Sidebar grouping projections and quick-search filtering.

use std::collections::HashMap;
use std::path::Path;

use akmux_protocol::{AttentionState, ThreadSpace, ThreadSummary};

use super::{DiscoveredProjectGroup, SessionSortMode, SidebarProjection, WorkspaceState};
use crate::i18n::Language;

impl WorkspaceState
{
    pub fn sidebar_projection(&self) -> SidebarProjection
    {
        let mut pinned_sessions = Vec::new();
        let mut ungrouped_sessions = Vec::new();
        let mut by_group: HashMap<String, Vec<ThreadSummary>> = HashMap::new();
        let mut by_project: HashMap<String, Vec<ThreadSummary>> = HashMap::new();
        let mut recent_project_threads = Vec::new();
        let mut discovered_threads = Vec::new();
        let mut attention_count = 0usize;

        for t in &self.threads {
            if t.archived || !self.enabled_agents.contains(&t.agent) {
                continue;
            }
            if t.attention != AttentionState::None {
                attention_count += 1;
            }
            match t.space {
                ThreadSpace::Session => {
                    if t.pinned {
                        pinned_sessions.push(t.clone());
                    } else if let Some(gid) = &t.group_id {
                        by_group.entry(gid.clone()).or_default().push(t.clone());
                    } else {
                        ungrouped_sessions.push(t.clone());
                    }
                }
                ThreadSpace::Project => {
                    recent_project_threads.push(t.clone());
                    if let Some(pid) = &t.project_id {
                        by_project.entry(pid.clone()).or_default().push(t.clone());
                    }
                }
                ThreadSpace::Discovered => discovered_threads.push(t.clone()),
            }
        }

        let sort_sessions = |list: &mut Vec<ThreadSummary>| match self.session_sort {
            SessionSortMode::Recent => list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)),
            SessionSortMode::Name => list.sort_by_key(|a| a.title.to_lowercase()),
        };
        sort_sessions(&mut pinned_sessions);
        sort_sessions(&mut ungrouped_sessions);

        let mut sorted_groups = self.session_groups.clone();
        sorted_groups.sort_by_key(|g| g.sort_order);
        let grouped_sessions = sorted_groups
            .into_iter()
            .map(|g| {
                let mut items = by_group.remove(&g.id).unwrap_or_default();
                sort_sessions(&mut items);
                (g, items)
            })
            .collect();

        let mut sorted_projects = self.projects.clone();
        sorted_projects.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| a.name.cmp(&b.name)));
        let project_buckets = sorted_projects
            .into_iter()
            .map(|p| {
                let items = by_project.remove(&p.id).unwrap_or_default();
                (p, items)
            })
            .collect();

        recent_project_threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        discovered_threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

        // Group discovered native CLI sessions by workspace project folder (like `agy resume` & Codex/Orca).
        let mut by_cwd: HashMap<String, Vec<ThreadSummary>> = HashMap::new();
        for t in &discovered_threads {
            let key = t.cwd.trim().to_owned();
            by_cwd.entry(key).or_default().push(t.clone());
        }
        let mut discovered_groups: Vec<DiscoveredProjectGroup> = by_cwd
            .into_iter()
            .map(|(cwd, mut threads)| {
                threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                let folder_name = Path::new(&cwd)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| {
                        if cwd.is_empty() {
                            match self.language {
                                Language::ZhCn => "其他会话".into(),
                                Language::English => "Other sessions".into(),
                            }
                        } else {
                            cwd.clone()
                        }
                    });
                DiscoveredProjectGroup { cwd, folder_name, threads }
            })
            .collect();
        discovered_groups.sort_by(|a, b| {
            let a_ts = a.threads.first().map(|t| t.updated_at.as_str()).unwrap_or("");
            let b_ts = b.threads.first().map(|t| t.updated_at.as_str()).unwrap_or("");
            b_ts.cmp(a_ts).then_with(|| a.folder_name.cmp(&b.folder_name))
        });

        SidebarProjection {
            pinned_sessions,
            grouped_sessions,
            ungrouped_sessions,
            project_buckets,
            recent_project_threads,
            discovered_threads,
            discovered_groups,
            attention_count,
        }
    }

    pub fn search_threads(&self, query: &str) -> Vec<ThreadSummary>
    {
        let q = query.trim().to_ascii_lowercase();
        let enabled = &self.enabled_agents;
        if q.is_empty() {
            return self.threads.iter().filter(|t| !t.archived && enabled.contains(&t.agent)).take(10).cloned().collect();
        }
        let group_names: HashMap<&str, &str> = self.session_groups.iter().map(|g| (g.id.as_str(), g.name.as_str())).collect();
        let proj_names: HashMap<&str, String> = self.projects.iter().map(|p| (p.id.as_str(), p.alias.clone().unwrap_or_else(|| p.name.clone()))).collect();
        self.threads
            .iter()
            .filter(|t| {
                if t.archived || !enabled.contains(&t.agent) {
                    return false;
                }
                t.title.to_ascii_lowercase().contains(&q)
                    || t.cwd.to_ascii_lowercase().contains(&q)
                    || t.agent.display_name().to_ascii_lowercase().contains(&q)
                    || t.group_id
                        .as_deref()
                        .and_then(|gid| group_names.get(gid))
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
                    || t.project_id
                        .as_deref()
                        .and_then(|pid| proj_names.get(pid))
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
            })
            .cloned()
            .collect()
    }
}
