use serde::{Deserialize, Serialize};

use super::AgentDescriptor;

pub type HostId = String;
pub type ThreadId = String;
pub type TurnId = String;
pub type SessionGroupId = String;
pub type ProjectId = String;
pub type WorktreeId = String;
pub type ScheduledTaskId = String;

/// First-class supported AI coding CLI agents in AkironMux v3.
/// Claude Code is intentionally excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind
{
    Codex,
    Antigravity,
    Pi,
}

impl AgentKind
{
    pub const ALL: [AgentKind; 3] = [AgentKind::Codex, AgentKind::Antigravity, AgentKind::Pi];

    pub fn key(self) -> &'static str
    {
        match self {
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Pi => "pi",
        }
    }

    /// Parses a canonical lowercase Agent key without silently coercing unknown IDs.
    pub fn parse_key(raw: &str) -> Option<Self>
    {
        match raw.trim().to_ascii_lowercase().as_str() {
            "codex" => Some(Self::Codex),
            "antigravity" => Some(Self::Antigravity),
            "pi" => Some(Self::Pi),
            _ => None,
        }
    }

    pub fn from_agent_id(id: &super::AgentId) -> Option<Self>
    {
        id.try_as_kind()
    }

    pub fn display_name(self) -> &'static str
    {
        match self {
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Pi => "Pi",
        }
    }

    pub fn executable_name(self) -> &'static str
    {
        match self {
            Self::Codex => "codex",
            Self::Antigravity => "agy",
            Self::Pi => "pi",
        }
    }
}

impl std::fmt::Display for AgentKind
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result
    {
        formatter.write_str(self.display_name())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind
{
    #[default]
    Local,
    Wsl,
    Remote,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostStatus
{
    #[default]
    Online,
    Connecting,
    Offline,
    OfflinePaused,
    NeedsAttention,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode
{
    #[default]
    LocalIpc,
    WslBridge,
    SshTunnel,
    DirectE2ee,
    E2eeRelay,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo
{
    pub host_id: HostId,
    pub display_name: String,
    #[serde(default)]
    pub kind: HostKind,
    #[serde(default)]
    pub status: HostStatus,
    #[serde(default)]
    pub transport: TransportMode,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub home_dir: String,
    #[serde(default)]
    pub general_root_dir: String,
    #[serde(default)]
    pub daemon_version: String,
    #[serde(default)]
    pub protocol_version: u32,
    #[serde(default)]
    pub distribution: Option<String>,
    #[serde(default)]
    pub latency_ms: Option<u32>,
    #[serde(default)]
    pub status_reason: Option<String>,
    #[serde(default)]
    pub enabled_agents: Vec<AgentKind>,
    #[serde(default)]
    pub registered_agents: Vec<AgentDescriptor>,
}

/// Canonical unique key identifying a native CLI session on a Host.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NativeSessionKey
{
    pub host_id: HostId,
    pub agent: AgentKind,
    pub native_session_id: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSpace
{
    #[default]
    Session,
    Project,
    Discovered,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionState
{
    #[default]
    None,
    /// Primary Agent Turn completed with no active child subagent runs.
    Completion,
    /// Primary Agent or child subagent is blocked on ApprovalRequest or user input.
    Interaction,
}

/// Specific user action currently blocking a thread in `AttentionState::Interaction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingInteractionKind
{
    Approval,
    Question,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionGroup
{
    pub id: SessionGroupId,
    pub name: String,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default)]
    pub collapsed: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project
{
    pub id: ProjectId,
    pub name: String,
    pub root_path: String,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub current_branch: Option<String>,
    #[serde(default)]
    pub is_dirty: bool,
    #[serde(default)]
    pub setup_hook: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo
{
    pub id: WorktreeId,
    pub project_id: ProjectId,
    pub slug: String,
    pub branch: String,
    pub base_branch: String,
    pub path: String,
    #[serde(default)]
    pub is_dirty: bool,
    #[serde(default)]
    pub allocated_port: Option<u16>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredSession
{
    pub key: NativeSessionKey,
    pub title: String,
    pub cwd: String,
    pub updated_at: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub subagent_count: u32,
}

/// Typed diagnostic/warning codes shared between daemon, desktop, and mobile
/// so clients localize messages without scraping English prose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCode
{
    CliNotFound,
    CliVersionBelowMinimum,
    CliVersionUnknown,
    AntigravityGatewayUnsupportedWindows,
    AntigravityAdminSettingsPresent,
    AntigravityAcpSettingsPresent,
    AntigravityEnvOverride,
    CredentialStoreUnavailable,
    HostVaultLocked,
    ExternalManagedConflict,
    CorruptNativeFile,
    ApprovalTimedOut,
    SchedulePausedOrphan,
    ActiveTurnsNotRestarted,
    BrowserRuntimeDisabled,
    SessionLockedInOtherApp,
}
