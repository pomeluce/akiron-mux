//! Unified `AgentAdapter` seam and optional capability sub-traits (`ADR-0001`).
//!
//! Adding a new Agent only requires implementing `AgentAdapter::descriptor()` and
//! `AgentAdapter::runtime()`. History, external session lock detection, model/command
//! catalogs, skills, MCP config, and global model configuration are optional sub-traits.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use akmux_protocol::*;

use crate::drivers::AgentDriver;
use crate::history::{NativeHistoryScanner, NativeSessionBundle, ScanReport};
use crate::session_lock::ExternalSessionLock;
use crate::storage::{DaemonStorage, StorageResult};

/// Optional capability: read-only native CLI history discovery, parsing, renaming, and deletion.
pub trait AgentHistoryCapability: Send + Sync
{
    fn scan(&self, scanner: &NativeHistoryScanner, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>;

    fn load_session_bundle(&self, scanner: &NativeHistoryScanner, source_path: &Path) -> NativeSessionBundle;

    fn resolve_source_path(&self, scanner: &NativeHistoryScanner, native_session_id: &str) -> Option<PathBuf>;

    /// Lightweight disk paths fingerprinted by the background watcher to detect external CLI updates.
    fn watch_roots(&self) -> Vec<PathBuf>;

    fn rename_session(&self, native_session_id: &str, new_title: &str, source_path: Option<&str>) -> Result<(), RpcError>;

    /// Archives or unarchives a native CLI session if supported by this Agent CLI.
    /// Returns `Ok(true)` when the native CLI updated its archive state, or `Ok(false)` when
    /// archiving is handled purely inside AkironMux metadata.
    fn archive_session(&self, _native_session_id: &str, _archived: bool) -> Result<bool, RpcError>
    {
        Ok(false)
    }

    fn delete_session(&self, native_session_id: &str, source_path: Option<&str>) -> Result<(), RpcError>;
}

/// Optional capability: detects when a native CLI session is open in another local application.
pub trait AgentSessionLockCapability: Send + Sync
{
    fn detect_external_lock(&self, native_session_id: &str, source_path: Option<&str>, fresh: bool) -> Option<ExternalSessionLock>;
}

/// Optional capability: per-Agent model catalog, built-in slash commands, and cache warmup.
pub trait AgentCatalogCapability: Send + Sync
{
    fn list_models(&self, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>;

    fn list_slash_commands(&self, enabled_skills: &[SkillEntryDto], cwd: Option<&Path>) -> Vec<SlashCommandInfo>;

    fn warm_cache(&self) {}
}

/// Optional capability: global Host-level model configuration (for Agents with `AgentModelScope::Global`).
pub trait AgentGlobalModelCapability: Send + Sync
{
    fn read_global_config(&self) -> AntigravityGlobalModelConfig;

    fn write_global_config(
        &self,
        model: &str,
        reasoning_effort: Option<&str>,
        orchestrator_planner: Option<&str>,
        orchestrator_executor: Option<&str>,
    ) -> Result<AntigravityGlobalModelConfig, RpcError>;
}

/// Optional capability: per-Agent skill directory roots and native enable/disable config I/O (`C1`).
pub trait AgentSkillConfigCapability: Send + Sync
{
    fn skills_dir(&self) -> PathBuf;

    fn builtin_skills_dir(&self) -> Option<PathBuf>
    {
        None
    }

    fn project_skills_dir(&self, _cwd: &Path) -> Option<PathBuf>
    {
        None
    }

    fn read_disabled_skills(&self) -> BTreeSet<String>;

    fn set_skill_enabled(&self, canonical_path: &str, enabled: bool) -> Result<(), RpcError>;
}

/// Optional capability: per-Agent native MCP server configuration CRUD (`C1`).
pub trait AgentMcpConfigCapability: Send + Sync
{
    fn list_mcp_servers(&self) -> Vec<McpServerDto>;

    #[allow(clippy::too_many_arguments)]
    fn save_mcp_server(&self, name: &str, transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>, enabled: bool) -> Result<(), RpcError>;

    fn toggle_mcp_server(&self, name: &str, enabled: bool) -> Result<(), RpcError>;

    fn delete_mcp_server(&self, name: &str) -> Result<(), RpcError>;
}

/// Unified vertical integration unit for one coding CLI Agent on a Host.
pub trait AgentAdapter: Send + Sync
{
    fn descriptor(&self) -> AgentDescriptor;

    fn runtime(&self) -> Arc<dyn AgentDriver>;

    /// Translates AkironMux's 4-tier `ApprovalPermissionMode` (or scheduled `UnattendedPolicy`)
    /// into driver-specific `(approval_policy, sandbox_mode)` startup/turn parameters.
    fn resolve_permission_policy(&self, mode: ApprovalPermissionMode, unattended: Option<UnattendedPolicy>) -> (Option<String>, Option<String>);

    /// Maps `(native_session_id, indexed_source_path)` to the target passed to `runtime().resume_session(...)`.
    fn resolve_resume_target(&self, native_session_id: &str, _source_path: Option<&str>) -> String
    {
        native_session_id.to_owned()
    }

    fn history(&self) -> Option<&dyn AgentHistoryCapability>
    {
        None
    }

    fn session_lock(&self) -> Option<&dyn AgentSessionLockCapability>
    {
        None
    }

    fn catalog(&self) -> Option<&dyn AgentCatalogCapability>
    {
        None
    }

    fn global_model(&self) -> Option<&dyn AgentGlobalModelCapability>
    {
        None
    }

    fn skill_config(&self) -> Option<&dyn AgentSkillConfigCapability>
    {
        None
    }

    fn mcp_config(&self) -> Option<&dyn AgentMcpConfigCapability>
    {
        None
    }
}
