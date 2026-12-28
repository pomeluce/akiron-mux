//! Vertical `AntigravityAgentAdapter` unifying ACP runtime, history, lock detection, catalogs, and global model config (`ADR-0001`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use akmux_protocol::*;

use super::traits::{
    AgentAdapter, AgentCatalogCapability, AgentGlobalModelCapability, AgentHistoryCapability, AgentMcpConfigCapability, AgentSessionLockCapability, AgentSkillConfigCapability,
};
use crate::drivers::agy::AgyAcpDriver;
use crate::drivers::AgentDriver;
use crate::history::{delete_native_session, rename_native_session, NativeHistoryRoots, NativeHistoryScanner, NativeSessionBundle, ScanReport};
use crate::session_lock::{detect_external_session_lock, ExternalSessionLock};
use crate::storage::{DaemonStorage, StorageResult};

pub struct AntigravityAgentAdapter
{
    driver: Arc<dyn AgentDriver>,
    home_dir: PathBuf,
    roots: NativeHistoryRoots,
}

impl AntigravityAgentAdapter
{
    pub fn new(home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        let driver = Arc::new(AgyAcpDriver::with_home(home_dir.clone()));
        Self::with_driver(driver, home_dir, roots)
    }

    pub fn with_driver(driver: Arc<dyn AgentDriver>, home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        Self { driver, home_dir, roots }
    }
}

impl AgentAdapter for AntigravityAgentAdapter
{
    fn descriptor(&self) -> AgentDescriptor
    {
        AgentDescriptor::builtin_for(AgentKind::Antigravity)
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
                ApprovalPermissionMode::Ask => (Some("ask".into()), None),
                ApprovalPermissionMode::AutoEdit => (Some("auto-edit".into()), None),
                ApprovalPermissionMode::FullAccess => (Some("full-access".into()), None),
            },
        }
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

    fn global_model(&self) -> Option<&dyn AgentGlobalModelCapability>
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

impl AgentHistoryCapability for AntigravityAgentAdapter
{
    fn scan(&self, scanner: &NativeHistoryScanner, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        scanner.scan_single_agent(AgentKind::Antigravity, storage, report)
    }

    fn load_session_bundle(&self, scanner: &NativeHistoryScanner, source_path: &Path) -> NativeSessionBundle
    {
        scanner.load_native_session_bundle(AgentKind::Antigravity, source_path)
    }

    fn resolve_source_path(&self, scanner: &NativeHistoryScanner, native_session_id: &str) -> Option<PathBuf>
    {
        scanner.resolve_native_source_path(AgentKind::Antigravity, native_session_id)
    }

    fn watch_roots(&self) -> Vec<PathBuf>
    {
        vec![
            self.roots.agy_home.join("conversation_summaries.db"),
            self.roots.agy_home.join("conversation_summaries.db-wal"),
            self.roots.agy_home.join("annotations"),
            self.roots.agy_home.join("presence"),
        ]
    }

    fn rename_session(&self, native_session_id: &str, new_title: &str, source_path: Option<&str>) -> Result<(), RpcError>
    {
        rename_native_session(AgentKind::Antigravity, native_session_id, new_title, source_path, &self.roots)
    }

    fn delete_session(&self, native_session_id: &str, source_path: Option<&str>) -> Result<(), RpcError>
    {
        delete_native_session(AgentKind::Antigravity, native_session_id, source_path, &self.roots)
    }
}

impl AgentSessionLockCapability for AntigravityAgentAdapter
{
    fn detect_external_lock(&self, native_session_id: &str, source_path: Option<&str>, fresh: bool) -> Option<ExternalSessionLock>
    {
        detect_external_session_lock(AgentKind::Antigravity, native_session_id, source_path, &self.roots, fresh)
    }
}

impl AgentCatalogCapability for AntigravityAgentAdapter
{
    fn list_models(&self, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>
    {
        crate::catalog::list_agent_models(AgentKind::Antigravity, &self.home_dir, snapshots)
    }

    fn list_slash_commands(&self, enabled_skills: &[SkillEntryDto], cwd: Option<&Path>) -> Vec<SlashCommandInfo>
    {
        crate::catalog::list_slash_commands(AgentKind::Antigravity, enabled_skills, &self.home_dir, cwd)
    }

    fn warm_cache(&self)
    {
        crate::catalog::warm_agy_models_cache(&self.home_dir);
    }
}

impl AgentGlobalModelCapability for AntigravityAgentAdapter
{
    fn read_global_config(&self) -> AntigravityGlobalModelConfig
    {
        crate::catalog::read_agy_global_model_config(&self.home_dir)
    }

    fn write_global_config(
        &self,
        model: &str,
        reasoning_effort: Option<&str>,
        orchestrator_planner: Option<&str>,
        orchestrator_executor: Option<&str>,
    ) -> Result<AntigravityGlobalModelConfig, RpcError>
    {
        crate::catalog::write_agy_global_model_config(&self.home_dir, model, reasoning_effort, orchestrator_planner, orchestrator_executor)
    }
}

impl AgentSkillConfigCapability for AntigravityAgentAdapter
{
    fn skills_dir(&self) -> PathBuf
    {
        self.roots.agy_home.join("skills")
    }

    fn builtin_skills_dir(&self) -> Option<PathBuf>
    {
        Some(self.roots.agy_home.join("builtin").join("skills"))
    }

    fn read_disabled_skills(&self) -> BTreeSet<String>
    {
        crate::skills::config::read_json_disabled_skills(&self.roots.agy_home.join("settings.json"))
    }

    fn set_skill_enabled(&self, canonical_path: &str, enabled: bool) -> Result<(), RpcError>
    {
        crate::skills::config::write_json_skill_disabled(&self.roots.agy_home.join("settings.json"), canonical_path, !enabled)
    }
}

impl AgentMcpConfigCapability for AntigravityAgentAdapter
{
    fn list_mcp_servers(&self) -> Vec<McpServerDto>
    {
        crate::mcp::config::read_json_mcp(AgentKind::Antigravity, &self.roots.agy_home.join("settings.json"))
    }

    fn save_mcp_server(&self, name: &str, transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>, enabled: bool) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::validate_mcp_transport(transport, command, args, url)?;
        crate::mcp::config::save_json_mcp(&self.roots.agy_home.join("settings.json"), &clean, transport, command, args, url, enabled)
    }

    fn toggle_mcp_server(&self, name: &str, enabled: bool) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::toggle_json_mcp(&self.roots.agy_home.join("settings.json"), &clean, enabled)
    }

    fn delete_mcp_server(&self, name: &str) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::delete_json_mcp(&self.roots.agy_home.join("settings.json"), &clean)
    }
}
