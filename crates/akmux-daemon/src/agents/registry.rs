//! Host-side `AgentRegistry` holding all registered `AgentAdapter`s (`ADR-0001`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::antigravity::AntigravityAgentAdapter;
use super::codex::CodexAgentAdapter;
use super::pi::PiAgentAdapter;
use super::traits::AgentAdapter;
use crate::drivers::AgentDriver;
use crate::history::NativeHistoryRoots;

pub struct AgentRegistry
{
    ordered: Vec<Arc<dyn AgentAdapter>>,
    by_id: HashMap<AgentId, Arc<dyn AgentAdapter>>,
    by_kind: HashMap<AgentKind, Arc<dyn AgentAdapter>>,
}

impl AgentRegistry
{
    pub fn empty() -> Self
    {
        Self {
            ordered: Vec::new(),
            by_id: HashMap::new(),
            by_kind: HashMap::new(),
        }
    }

    pub fn register(&mut self, adapter: Arc<dyn AgentAdapter>)
    {
        let desc = adapter.descriptor();
        let aid = desc.agent_id();
        if let Some(slot) = self.ordered.iter_mut().find(|a| a.descriptor().agent_id() == aid) {
            *slot = adapter.clone();
        } else {
            self.ordered.push(adapter.clone());
        }
        self.by_id.insert(aid, adapter.clone());
        self.by_kind.insert(desc.id, adapter);
    }

    /// Registers all built-in Host Agents in canonical order (Codex, Antigravity, Pi).
    pub fn default_for_host(home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        let mut reg = Self::empty();
        reg.register(Arc::new(CodexAgentAdapter::new(home_dir.clone(), roots.clone())));
        reg.register(Arc::new(AntigravityAgentAdapter::new(home_dir.clone(), roots.clone())));
        reg.register(Arc::new(PiAgentAdapter::new(home_dir, roots)));
        reg
    }

    /// Test helper: builds a registry with custom `AgentDriver` overrides (e.g. `FakeDriver`).
    pub fn with_driver_overrides(home_dir: PathBuf, roots: NativeHistoryRoots, overrides: HashMap<AgentKind, Arc<dyn AgentDriver>>) -> Self
    {
        let mut reg = Self::empty();
        if let Some(d) = overrides.get(&AgentKind::Codex).cloned() {
            reg.register(Arc::new(CodexAgentAdapter::with_driver(d, home_dir.clone(), roots.clone())));
        } else {
            reg.register(Arc::new(CodexAgentAdapter::new(home_dir.clone(), roots.clone())));
        }
        if let Some(d) = overrides.get(&AgentKind::Antigravity).cloned() {
            reg.register(Arc::new(AntigravityAgentAdapter::with_driver(d, home_dir.clone(), roots.clone())));
        } else {
            reg.register(Arc::new(AntigravityAgentAdapter::new(home_dir.clone(), roots.clone())));
        }
        if let Some(d) = overrides.get(&AgentKind::Pi).cloned() {
            reg.register(Arc::new(PiAgentAdapter::with_driver(d, home_dir, roots)));
        } else {
            reg.register(Arc::new(PiAgentAdapter::new(home_dir, roots)));
        }
        reg
    }

    pub fn get(&self, agent: AgentKind) -> Option<Arc<dyn AgentAdapter>>
    {
        self.by_kind.get(&agent).cloned()
    }

    pub fn get_by_id(&self, agent_id: &AgentId) -> Option<Arc<dyn AgentAdapter>>
    {
        self.by_id.get(agent_id).cloned()
    }

    pub fn all(&self) -> &[Arc<dyn AgentAdapter>]
    {
        &self.ordered
    }

    pub fn descriptors(&self) -> Vec<AgentDescriptor>
    {
        self.ordered.iter().map(|a| a.descriptor()).collect()
    }

    /// Detects which registered Agents have their CLI executable installed on `PATH`.
    pub fn detect_installed_agents(&self) -> BTreeSet<AgentKind>
    {
        let mut detected = BTreeSet::new();
        if let Ok(path_var) = std::env::var("PATH") {
            let dirs: Vec<PathBuf> = std::env::split_paths(&path_var).collect();
            for adapter in &self.ordered {
                let desc = adapter.descriptor();
                if dirs.iter().any(|dir| dir.join(&desc.executable).is_file()) {
                    detected.insert(desc.id);
                }
            }
        }
        detected
    }

    /// Resolves `(approval_policy, sandbox_mode)` via the registered Agent Adapter.
    pub fn resolve_permission_policy(&self, agent: AgentKind, mode: ApprovalPermissionMode, unattended: Option<UnattendedPolicy>) -> (Option<String>, Option<String>)
    {
        self.by_kind.get(&agent).map(|a| a.resolve_permission_policy(mode, unattended)).unwrap_or((None, None))
    }

    /// Collects all lightweight disk watch roots for currently enabled Agents.
    pub fn watch_roots_for_enabled(&self, enabled: &BTreeSet<AgentKind>) -> Vec<PathBuf>
    {
        let mut roots = Vec::new();
        for adapter in &self.ordered {
            if !enabled.contains(&adapter.descriptor().id) {
                continue;
            }
            if let Some(hist) = adapter.history() {
                roots.extend(hist.watch_roots());
            }
        }
        roots
    }

    /// Warms optional startup caches (such as dynamic CLI model lists) for enabled Agents.
    pub fn warm_enabled_caches(&self, enabled: &BTreeSet<AgentKind>)
    {
        for adapter in &self.ordered {
            if enabled.contains(&adapter.descriptor().id) {
                if let Some(cat) = adapter.catalog() {
                    cat.warm_cache();
                }
            }
        }
    }

    /// Lists configured MCP servers across all enabled Agents via `AgentMcpConfigCapability` (`C1`).
    pub fn list_mcp_servers(&self, enabled: &[AgentKind]) -> Vec<McpServerDto>
    {
        let mut out = Vec::new();
        for &agent in enabled {
            if let Some(mcp) = self.by_kind.get(&agent).and_then(|a| a.mcp_config()) {
                out.extend(mcp.list_mcp_servers());
            }
        }
        out.sort_by(|a, b| a.agent.key().cmp(b.agent.key()).then_with(|| a.name.cmp(&b.name)));
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_mcp_server(
        &self,
        agent: AgentKind,
        name: &str,
        transport: McpTransportKind,
        command: Option<&str>,
        args: &[String],
        url: Option<&str>,
        enabled: bool,
    ) -> Result<(), RpcError>
    {
        let adapter = self
            .by_kind
            .get(&agent)
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("agent `{}` not registered", agent.key())))?;
        let mcp = adapter
            .mcp_config()
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("{} does not support MCP config", agent.display_name())))?;
        mcp.save_mcp_server(name, transport, command, args, url, enabled)
    }

    pub fn toggle_mcp_server(&self, agent: AgentKind, name: &str, enabled: bool) -> Result<(), RpcError>
    {
        let adapter = self
            .by_kind
            .get(&agent)
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("agent `{}` not registered", agent.key())))?;
        let mcp = adapter
            .mcp_config()
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("{} does not support MCP config", agent.display_name())))?;
        mcp.toggle_mcp_server(name, enabled)
    }

    pub fn delete_mcp_server(&self, agent: AgentKind, name: &str) -> Result<(), RpcError>
    {
        let adapter = self
            .by_kind
            .get(&agent)
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("agent `{}` not registered", agent.key())))?;
        let mcp = adapter
            .mcp_config()
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("{} does not support MCP config", agent.display_name())))?;
        mcp.delete_mcp_server(name)
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn default_registry_exposes_descriptors_capabilities_and_watch_roots()
    {
        let home = PathBuf::from("/tmp/akmux-reg-test");
        let roots = NativeHistoryRoots::for_home(&home);
        let reg = AgentRegistry::default_for_host(home, roots);
        let descs = reg.descriptors();
        assert_eq!(descs.len(), 3);
        assert_eq!(descs[0].key, "codex");
        assert_eq!(descs[0].model_scope, AgentModelScope::PerThread);
        assert_eq!(descs[1].key, "antigravity");
        assert_eq!(descs[1].model_scope, AgentModelScope::Global);
        assert!(descs[1].capabilities.orchestrator_mode);
        assert_eq!(descs[2].key, "pi");

        // Only Antigravity provides global model capability; Pi overrides resume target with source path.
        assert!(reg.get(AgentKind::Antigravity).unwrap().global_model().is_some());
        assert!(reg.get(AgentKind::Codex).unwrap().global_model().is_none());
        assert_eq!(reg.get(AgentKind::Pi).unwrap().resolve_resume_target("sid-1", Some("/tmp/s1.jsonl")), "/tmp/s1.jsonl");
        assert_eq!(reg.get(AgentKind::Codex).unwrap().resolve_resume_target("sid-1", Some("/tmp/s1.jsonl")), "sid-1");

        let mut enabled = BTreeSet::new();
        enabled.insert(AgentKind::Codex);
        let watch_paths = reg.watch_roots_for_enabled(&enabled);
        assert!(watch_paths.iter().any(|p| p.ends_with("state_5.sqlite")));
        assert!(!watch_paths.iter().any(|p| p.ends_with("conversation_summaries.db")));
    }

    #[test]
    fn registry_routes_mcp_and_skill_capabilities_per_agent()
    {
        let dir = tempfile::tempdir().unwrap();
        let roots = NativeHistoryRoots::for_home(dir.path());
        let reg = AgentRegistry::default_for_host(dir.path().to_path_buf(), roots);

        reg.save_mcp_server(AgentKind::Codex, "docs", McpTransportKind::Stdio, Some("npx"), &["-y".into()], None, true)
            .unwrap();
        let list = reg.list_mcp_servers(&[AgentKind::Codex, AgentKind::Pi]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].agent, AgentKind::Codex);
        assert_eq!(list[0].name, "docs");
        assert!(list[0].enabled);

        reg.toggle_mcp_server(AgentKind::Codex, "docs", false).unwrap();
        assert!(!reg.list_mcp_servers(&[AgentKind::Codex])[0].enabled);

        reg.delete_mcp_server(AgentKind::Codex, "docs").unwrap();
        assert!(reg.list_mcp_servers(&[AgentKind::Codex]).is_empty());
    }
}
