//! Vertical `PiAgentAdapter` unifying Pi RPC runtime, history, lock detection, and catalogs (`ADR-0001`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use akmux_protocol::*;

use super::traits::{AgentAdapter, AgentCatalogCapability, AgentHistoryCapability, AgentMcpConfigCapability, AgentSessionLockCapability, AgentSkillConfigCapability};
use crate::drivers::pi::PiRpcDriver;
use crate::drivers::AgentDriver;
use crate::history::{delete_native_session, rename_native_session, NativeHistoryRoots, NativeHistoryScanner, NativeSessionBundle, ScanReport};
use crate::session_lock::{detect_external_session_lock, ExternalSessionLock};
use crate::storage::{DaemonStorage, StorageResult};

pub struct PiAgentAdapter
{
    driver: Arc<dyn AgentDriver>,
    home_dir: PathBuf,
    roots: NativeHistoryRoots,
}

impl PiAgentAdapter
{
    pub fn new(home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        Self::with_driver(Arc::new(PiRpcDriver::default()), home_dir, roots)
    }

    pub fn with_driver(driver: Arc<dyn AgentDriver>, home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        Self { driver, home_dir, roots }
    }
}

impl AgentAdapter for PiAgentAdapter
{
    fn descriptor(&self) -> AgentDescriptor
    {
        AgentDescriptor::builtin_for(AgentKind::Pi)
    }

    fn runtime(&self) -> Arc<dyn AgentDriver>
    {
        self.driver.clone()
    }

    fn resolve_permission_policy(&self, mode: ApprovalPermissionMode, unattended: Option<UnattendedPolicy>) -> (Option<String>, Option<String>)
    {
        match unattended {
            Some(UnattendedPolicy::ReadOnly) => (Some("never".into()), Some("read-only".into())),
            Some(UnattendedPolicy::WorktreeSandbox) => (Some("never".into()), Some("workspace-write".into())),
            Some(UnattendedPolicy::PauseOnApproval) => (Some("on-request".into()), Some("workspace-write".into())),
            None => match mode {
                ApprovalPermissionMode::Plan => (Some("plan".into()), Some("read-only".into())),
                _ => (None, None),
            },
        }
    }

    /// Pi CLI resumes native sessions via their `.jsonl` session file path when indexed.
    fn resolve_resume_target(&self, native_session_id: &str, source_path: Option<&str>) -> String
    {
        source_path.map(str::trim).filter(|p| !p.is_empty()).unwrap_or(native_session_id).to_owned()
    }

    fn history(&self) -> Option<&dyn AgentHistoryCapability>
    {
        Some(self)
    }

    fn session_lock(&self) -> Option<&dyn AgentSessionLockCapability>
    {
        Some(self)
    }

    fn catalog(&self) -> Option<&dyn AgentCatalogCapability>
    {
        Some(self)
    }

    fn skill_config(&self) -> Option<&dyn AgentSkillConfigCapability>
    {
        Some(self)
    }

    fn mcp_config(&self) -> Option<&dyn AgentMcpConfigCapability>
    {
        Some(self)
    }
}

impl AgentHistoryCapability for PiAgentAdapter
{
    fn scan(&self, scanner: &NativeHistoryScanner, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        scanner.scan_single_agent(AgentKind::Pi, storage, report)
    }

    fn load_session_bundle(&self, scanner: &NativeHistoryScanner, source_path: &Path) -> NativeSessionBundle
    {
        scanner.load_native_session_bundle(AgentKind::Pi, source_path)
    }

    fn resolve_source_path(&self, scanner: &NativeHistoryScanner, native_session_id: &str) -> Option<PathBuf>
    {
        scanner.resolve_native_source_path(AgentKind::Pi, native_session_id)
    }

    fn watch_roots(&self) -> Vec<PathBuf>
    {
        vec![self.roots.pi_home.join("sessions")]
    }

    fn rename_session(&self, native_session_id: &str, new_title: &str, source_path: Option<&str>) -> Result<(), RpcError>
    {
        rename_native_session(AgentKind::Pi, native_session_id, new_title, source_path, &self.roots)
    }

    fn delete_session(&self, native_session_id: &str, source_path: Option<&str>) -> Result<(), RpcError>
    {
        delete_native_session(AgentKind::Pi, native_session_id, source_path, &self.roots)
    }
}

impl AgentSessionLockCapability for PiAgentAdapter
{
    fn detect_external_lock(&self, native_session_id: &str, source_path: Option<&str>, fresh: bool) -> Option<ExternalSessionLock>
    {
        detect_external_session_lock(AgentKind::Pi, native_session_id, source_path, &self.roots, fresh)
    }
}

impl AgentCatalogCapability for PiAgentAdapter
{
    fn list_models(&self, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>
    {
        crate::catalog::list_agent_models(AgentKind::Pi, &self.home_dir, snapshots)
    }

    fn list_slash_commands(&self, enabled_skills: &[SkillEntryDto], cwd: Option<&Path>) -> Vec<SlashCommandInfo>
    {
        crate::catalog::list_slash_commands(AgentKind::Pi, enabled_skills, &self.home_dir, cwd)
    }
}

impl AgentSkillConfigCapability for PiAgentAdapter
{
    fn skills_dir(&self) -> PathBuf
    {
        self.roots.pi_home.join("skills")
    }

    fn project_skills_dir(&self, cwd: &Path) -> Option<PathBuf>
    {
        Some(cwd.join(".pi").join("skills"))
    }

    fn read_disabled_skills(&self) -> BTreeSet<String>
    {
        crate::skills::config::read_json_disabled_skills(&self.roots.pi_home.join("settings.json"))
    }

    fn set_skill_enabled(&self, canonical_path: &str, enabled: bool) -> Result<(), RpcError>
    {
        crate::skills::config::write_json_skill_disabled(&self.roots.pi_home.join("settings.json"), canonical_path, !enabled)
    }
}

impl AgentMcpConfigCapability for PiAgentAdapter
{
    fn list_mcp_servers(&self) -> Vec<McpServerDto>
    {
        crate::mcp::config::read_json_mcp(AgentKind::Pi, &self.roots.pi_home.join("mcp.json"))
    }

    fn save_mcp_server(&self, name: &str, transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>, enabled: bool) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::validate_mcp_transport(transport, command, args, url)?;
        crate::mcp::config::save_json_mcp(&self.roots.pi_home.join("mcp.json"), &clean, transport, command, args, url, enabled)
    }

    fn toggle_mcp_server(&self, name: &str, enabled: bool) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::toggle_json_mcp(&self.roots.pi_home.join("mcp.json"), &clean, enabled)
    }

    fn delete_mcp_server(&self, name: &str) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::delete_json_mcp(&self.roots.pi_home.join("mcp.json"), &clean)
    }
}
