//! Vertical `CodexAgentAdapter` unifying Codex runtime, history, lock detection, and catalogs (`ADR-0001`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use akmux_protocol::*;

use super::traits::{AgentAdapter, AgentCatalogCapability, AgentHistoryCapability, AgentMcpConfigCapability, AgentSessionLockCapability, AgentSkillConfigCapability};
use crate::drivers::codex::CodexAppServerDriver;
use crate::drivers::AgentDriver;
use crate::history::{archive_native_session, delete_native_session, rename_native_session, NativeHistoryRoots, NativeHistoryScanner, NativeSessionBundle, ScanReport};
use crate::session_lock::{detect_external_session_lock, ExternalSessionLock};
use crate::storage::{DaemonStorage, StorageResult};

pub struct CodexAgentAdapter
{
    driver: Arc<dyn AgentDriver>,
    home_dir: PathBuf,
    roots: NativeHistoryRoots,
}

impl CodexAgentAdapter
{
    pub fn new(home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        Self::with_driver(Arc::new(CodexAppServerDriver::default()), home_dir, roots)
    }

    pub fn with_driver(driver: Arc<dyn AgentDriver>, home_dir: PathBuf, roots: NativeHistoryRoots) -> Self
    {
        Self { driver, home_dir, roots }
    }
}

impl AgentAdapter for CodexAgentAdapter
{
    fn descriptor(&self) -> AgentDescriptor
    {
        AgentDescriptor::builtin_for(AgentKind::Codex)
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
                ApprovalPermissionMode::Plan => (Some("untrusted".into()), Some("read-only".into())),
                ApprovalPermissionMode::Ask => (Some("untrusted".into()), Some("workspace-write".into())),
                ApprovalPermissionMode::AutoEdit => (Some("on-request".into()), Some("workspace-write".into())),
                ApprovalPermissionMode::FullAccess => (Some("never".into()), Some("danger-full-access".into())),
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

    fn skill_config(&self) -> Option<&dyn AgentSkillConfigCapability>
    {
        Some(self)
    }

    fn mcp_config(&self) -> Option<&dyn AgentMcpConfigCapability>
    {
        Some(self)
    }
}

impl AgentHistoryCapability for CodexAgentAdapter
{
    fn scan(&self, scanner: &NativeHistoryScanner, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        scanner.scan_single_agent(AgentKind::Codex, storage, report)
    }

    fn load_session_bundle(&self, scanner: &NativeHistoryScanner, source_path: &Path) -> NativeSessionBundle
    {
        scanner.load_native_session_bundle(AgentKind::Codex, source_path)
    }

    fn resolve_source_path(&self, scanner: &NativeHistoryScanner, native_session_id: &str) -> Option<PathBuf>
    {
        scanner.resolve_native_source_path(AgentKind::Codex, native_session_id)
    }

    fn watch_roots(&self) -> Vec<PathBuf>
    {
        vec![
            self.roots.codex_home.join("state_5.sqlite"),
            self.roots.codex_home.join("state_5.sqlite-wal"),
            self.roots.codex_home.join("session_index.jsonl"),
            self.roots.codex_home.join("sessions"),
        ]
    }

    fn rename_session(&self, native_session_id: &str, new_title: &str, source_path: Option<&str>) -> Result<(), RpcError>
    {
        rename_native_session(AgentKind::Codex, native_session_id, new_title, source_path, &self.roots)
    }

    fn archive_session(&self, native_session_id: &str, archived: bool) -> Result<bool, RpcError>
    {
        archive_native_session(AgentKind::Codex, native_session_id, archived, &self.roots)
    }

    fn delete_session(&self, native_session_id: &str, source_path: Option<&str>) -> Result<(), RpcError>
    {
        delete_native_session(AgentKind::Codex, native_session_id, source_path, &self.roots)
    }
}

impl AgentSessionLockCapability for CodexAgentAdapter
{
    fn detect_external_lock(&self, native_session_id: &str, source_path: Option<&str>, fresh: bool) -> Option<ExternalSessionLock>
    {
        detect_external_session_lock(AgentKind::Codex, native_session_id, source_path, &self.roots, fresh)
    }
}

impl AgentCatalogCapability for CodexAgentAdapter
{
    fn list_models(&self, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>
    {
        crate::catalog::list_agent_models(AgentKind::Codex, &self.home_dir, snapshots)
    }

    fn list_slash_commands(&self, enabled_skills: &[SkillEntryDto], cwd: Option<&Path>) -> Vec<SlashCommandInfo>
    {
        crate::catalog::list_slash_commands(AgentKind::Codex, enabled_skills, &self.home_dir, cwd)
    }
}

impl AgentSkillConfigCapability for CodexAgentAdapter
{
    fn skills_dir(&self) -> PathBuf
    {
        self.roots.codex_home.join("skills")
    }

    fn project_skills_dir(&self, cwd: &Path) -> Option<PathBuf>
    {
        Some(cwd.join(".codex").join("skills"))
    }

    fn read_disabled_skills(&self) -> BTreeSet<String>
    {
        crate::skills::config::read_codex_disabled_paths(&self.roots.codex_home.join("config.toml"))
    }

    fn set_skill_enabled(&self, canonical_path: &str, enabled: bool) -> Result<(), RpcError>
    {
        crate::skills::config::write_codex_skill_enabled(&self.roots.codex_home.join("config.toml"), canonical_path, enabled)
    }
}

impl AgentMcpConfigCapability for CodexAgentAdapter
{
    fn list_mcp_servers(&self) -> Vec<McpServerDto>
    {
        crate::mcp::config::read_codex_mcp(&self.roots.codex_home.join("config.toml"))
    }

    fn save_mcp_server(&self, name: &str, transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>, enabled: bool) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::validate_mcp_transport(transport, command, args, url)?;
        crate::mcp::config::save_codex_mcp(&self.roots.codex_home.join("config.toml"), &clean, transport, command, args, url, enabled)
    }

    fn toggle_mcp_server(&self, name: &str, enabled: bool) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::toggle_codex_mcp(&self.roots.codex_home.join("config.toml"), &clean, enabled)
    }

    fn delete_mcp_server(&self, name: &str) -> Result<(), RpcError>
    {
        let clean = crate::mcp::config::validate_server_name(name)?;
        crate::mcp::config::delete_codex_mcp(&self.roots.codex_home.join("config.toml"), &clean)
    }
}
