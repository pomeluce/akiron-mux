use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

use crate::domain::{AgentKind, DiagnosticCode, HostId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderMode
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
#[serde(rename_all = "snake_case")]
pub enum HostVaultMode
{
    #[default]
    OsKeyring,
    HostVault,
    ClientBrokered,
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostVaultStatus
{
    pub mode: HostVaultMode,
    pub unlocked: bool,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderAuthKind
{
    #[default]
    Missing,
    Official,
    AkmuxThirdParty,
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderAuthStateDto
{
    pub kind: ProviderAuthKind,
    #[serde(default)]
    pub present: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProviderSyncStateDto
{
    InSync,
    OutOfSync
    {
        #[serde(default)]
        details: String,
    },
    #[default]
    NeverApplied,
    ExternalManagedConflict
    {
        #[serde(default)]
        details: String,
    },
    NativeMissing
    {
        #[serde(default)]
        details: String,
    },
    Corrupt
    {
        #[serde(default)]
        details: String,
    },
    NotInstalled,
    Unsupported
    {
        #[serde(default)]
        details: String,
    },
    NeedsAttention
    {
        #[serde(default)]
        details: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexReasoningEffortDto
{
    pub effort: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexModelDto
{
    pub slug: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_context_window: Option<u64>,
    #[serde(default)]
    pub effective_context_window_percent: Option<u8>,
    #[serde(default)]
    pub default_reasoning_level: Option<String>,
    #[serde(default)]
    pub supported_reasoning_levels: Vec<CodexReasoningEffortDto>,
    #[serde(default)]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub truncation_mode: Option<String>,
    #[serde(default)]
    pub truncation_limit: Option<u64>,
    #[serde(default)]
    pub supports_parallel_tool_calls: Option<bool>,
    #[serde(default)]
    pub support_verbosity: Option<bool>,
    #[serde(default)]
    pub default_verbosity: Option<String>,
    #[serde(default)]
    pub supports_search_tool: Option<bool>,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexCatalogDto
{
    #[serde(default)]
    pub models: Vec<CodexModelDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexProfileDto
{
    pub base_url: String,
    #[serde(default)]
    pub catalog: Option<CodexCatalogDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntigravityProfileDto
{
    pub url: String,
    #[serde(default)]
    pub wire_protocol: WireProtocol,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PiModelDto
{
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub api: Option<String>,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PiProfileDto
{
    pub provider_id: String,
    pub base_url: String,
    #[serde(default = "default_pi_api")]
    pub api: String,
    #[serde(default)]
    pub models: Vec<PiModelDto>,
}

fn default_pi_api() -> String
{
    "openai-responses".into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderProfileDto
{
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mode: ProviderMode,
    #[serde(default)]
    pub has_saved_secret: bool,
    #[serde(default)]
    pub codex: Option<CodexProfileDto>,
    #[serde(default)]
    pub antigravity: Option<AntigravityProfileDto>,
    #[serde(default)]
    pub pi: Option<PiProfileDto>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDetectionDto
{
    pub installed: bool,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub executable: Option<String>,
    #[serde(default)]
    pub below_minimum: bool,
    #[serde(default)]
    pub minimum_version: Option<String>,
    #[serde(default)]
    pub gateway_supported: bool,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub warning_codes: Vec<DiagnosticCode>,
    #[serde(default)]
    pub config_paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProviderSnapshot
{
    pub host_id: HostId,
    pub agent: AgentKind,
    pub detection: ProviderDetectionDto,
    pub sync: ProviderSyncStateDto,
    #[serde(default)]
    pub auth: Option<ProviderAuthStateDto>,
    #[serde(default)]
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub profiles: Vec<ProviderProfileDto>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub active_turn_count: u32,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPreviewFile
{
    pub logical_name: String,
    pub native_path: String,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPreviewChange
{
    pub field: String,
    pub current: String,
    pub desired: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPreviewSecretChange
{
    pub field: String,
    pub current_present: bool,
    pub desired_present: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderApplyPreview
{
    pub agent: AgentKind,
    pub profile_id: String,
    pub files: Vec<ProviderPreviewFile>,
    pub managed_changes: Vec<ProviderPreviewChange>,
    pub secret_changes: Vec<ProviderPreviewSecretChange>,
    pub warnings: Vec<String>,
    pub sync: ProviderSyncStateDto,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderApplyOptions
{
    #[serde(default)]
    pub force_override: bool,
}

/// Transient secret transmitted over an authenticated/E2EE channel for
/// Client-Brokered Apply; never printed in `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransientSecretPayload
{
    pub value: String,
}

impl fmt::Debug for TransientSecretPayload
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter.write_str("TransientSecretPayload(••••)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderApplyOutcome
{
    pub agent: AgentKind,
    pub profile_id: String,
    #[serde(default)]
    pub backup_id: Option<String>,
    #[serde(default)]
    pub files_written: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub active_turn_count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuotaBucketDto
{
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub window: String,
    /// Remaining fraction in `[0.0, 1.0]` when available.
    #[serde(default)]
    pub remaining_fraction: Option<f32>,
    /// Remaining percentage in `[0, 100]` when available.
    #[serde(default)]
    pub remaining_percent: Option<u8>,
    #[serde(default)]
    pub reset_at: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuotaGroupDto
{
    pub name: String,
    #[serde(default)]
    pub buckets: Vec<QuotaBucketDto>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OfficialAccountQuotaDto
{
    pub agent: AgentKind,
    #[serde(default)]
    pub plan_label: Option<String>,
    #[serde(default)]
    pub credits_summary: Option<String>,
    #[serde(default)]
    pub groups: Vec<QuotaGroupDto>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderBackupRecord
{
    pub id: String,
    pub agent: AgentKind,
    pub created_at: String,
    pub reason: String,
    #[serde(default)]
    pub contains_secrets: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub file_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderRestoreOutcome
{
    pub backup_id: String,
    #[serde(default)]
    pub new_backup_id: Option<String>,
    #[serde(default)]
    pub files_restored: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderImportPreview
{
    pub agent: AgentKind,
    pub mode: ProviderMode,
    pub suggested_name: String,
    pub summary: String,
    pub has_secret: bool,
    #[serde(default)]
    pub source_files: Vec<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}
