mod config;
mod profile;
mod validation;

#[cfg(test)]
mod tests;

pub use config::{AppConfig, AppliedState, Target, ToolDetection, ToolState, ToolStates, UiSettings};
pub use profile::{codex_provider_name, AntigravityProfile, CodexProfile, PiModel, PiProfile, Profile};
pub use validation::{credential_ref, now_rfc3339, slug, validate_credential_ref, validate_url};

use serde::{Deserialize, Serialize};

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const MANAGEMENT_MARKER: &str = "akmux";
pub const MANAGED_CODEX_PROVIDER_ID: &str = "akmux";
pub const OFFICIAL_CODEX_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";
pub const ANTIGRAVITY_MINIMUM_CLI_VERSION: &str = "1.2.15";

pub type HostId = String;
pub type ProviderProfile = Profile;
/// Unified canonical Agent identifier (eliminates the legacy duplicate `ToolId` enum, `ADR-0001`).
pub type ToolId = akmux_protocol::AgentKind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind
{
    #[default]
    Native,
    Wsl,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetStatus
{
    #[default]
    Ready,
    Missing,
    NeedsAttention,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileMode
{
    #[default]
    Official,
    ThirdParty,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireProtocol
{
    #[default]
    Genai,
    Openai,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language
{
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en")]
    English,
}

impl Language
{
    pub fn code(self) -> &'static str
    {
        match self {
            Self::ZhCn => "zh-CN",
            Self::English => "en",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeModePreference
{
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinuxTitlebarStyle
{
    #[default]
    Embedded,
    System,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityState
{
    #[default]
    Unknown,
    Supported,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncState
{
    NeverApplied,
    InSync,
    OutOfSync
    {
        details: String,
    },
    ExternalManagedConflict
    {
        details: String,
    },
    ExternalUnmanagedChange
    {
        details: String,
    },
    NativeMissing
    {
        details: String,
    },
    Corrupt
    {
        details: String,
    },
    Unsupported
    {
        details: String,
    },
    NotInstalled,
    NeedsAttention
    {
        details: String,
    },
}

impl SyncState
{
    pub fn label_key(&self) -> &'static str
    {
        match self {
            Self::NeverApplied => "sync.never_applied",
            Self::InSync => "sync.in_sync",
            Self::OutOfSync { .. } => "sync.out_of_sync",
            Self::ExternalManagedConflict { .. } => "sync.external_conflict",
            Self::ExternalUnmanagedChange { .. } => "sync.external_unmanaged",
            Self::NativeMissing { .. } => "sync.native_missing",
            Self::Corrupt { .. } => "sync.corrupt",
            Self::Unsupported { .. } => "sync.unsupported",
            Self::NotInstalled => "sync.not_installed",
            Self::NeedsAttention { .. } => "sync.needs_attention",
        }
    }
}
