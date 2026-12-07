use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::core::error::{Error, Result};
use crate::core::redaction::redact_text;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const MANAGEMENT_MARKER: &str = "akmux";
pub const MANAGED_CODEX_PROVIDER_ID: &str = "akmux";
pub const OFFICIAL_CODEX_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";
pub const ANTIGRAVITY_MINIMUM_CLI_VERSION: &str = "1.2.15";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolId
{
    Antigravity,
    Codex,
    ClaudeCode,
}

impl ToolId
{
    pub const ALL: [ToolId; 3] = [ToolId::Antigravity, ToolId::Codex, ToolId::ClaudeCode];

    pub fn key(self) -> &'static str
    {
        match self {
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::ClaudeCode => "claude_code",
        }
    }

    pub fn display_name(self) -> &'static str
    {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
        }
    }

    pub fn default_dir_name(self) -> &'static str
    {
        match self {
            Self::Antigravity => ".antigravity",
            Self::Codex => ".codex",
            Self::ClaudeCode => ".claude",
        }
    }
}

impl std::fmt::Display for ToolId
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result
    {
        formatter.write_str(self.display_name())
    }
}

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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppConfig
{
    pub schema_version: u32,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub ui: UiSettings,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl Default for AppConfig
{
    fn default() -> Self
    {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            targets: Vec::new(),
            ui: UiSettings::default(),
            extra: Map::new(),
        }
    }
}

impl AppConfig
{
    pub fn validate(&self) -> Result<()>
    {
        if self.schema_version > CONFIG_SCHEMA_VERSION {
            return Err(Error::ConfigVersion {
                found: self.schema_version,
                supported: CONFIG_SCHEMA_VERSION,
            });
        }
        if self.schema_version == 0 {
            return Err(Error::ConfigVersion {
                found: 0,
                supported: CONFIG_SCHEMA_VERSION,
            });
        }

        let mut ids = std::collections::BTreeSet::new();
        for target in &self.targets {
            if target.id.trim().is_empty() {
                return Err(Error::invalid("target id must not be empty"));
            }
            if !ids.insert(target.id.clone()) {
                return Err(Error::invalid(format!("duplicate target id: {}", target.id)));
            }
            target.validate()?;
        }
        Ok(())
    }

    pub fn target(&self, id: &str) -> Result<&Target>
    {
        self.targets.iter().find(|target| target.id == id).ok_or_else(|| Error::TargetNotFound(id.to_owned()))
    }

    pub fn target_mut(&mut self, id: &str) -> Result<&mut Target>
    {
        self.targets.iter_mut().find(|target| target.id == id).ok_or_else(|| Error::TargetNotFound(id.to_owned()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UiSettings
{
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub theme: ThemeModePreference,
    #[serde(default)]
    pub linux_titlebar: LinuxTitlebarStyle,
    #[serde(default)]
    pub reduce_transparency: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl Default for UiSettings
{
    fn default() -> Self
    {
        Self {
            language: Language::ZhCn,
            theme: ThemeModePreference::System,
            linux_titlebar: LinuxTitlebarStyle::Embedded,
            reduce_transparency: false,
            reduce_motion: false,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Target
{
    pub id: String,
    #[serde(default)]
    pub kind: TargetKind,
    pub display_name: String,
    #[serde(default)]
    pub distribution: Option<String>,
    #[serde(default)]
    pub user: Option<String>,
    /// HOME as seen from inside the target. For WSL this is a Linux path.
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub status: TargetStatus,
    #[serde(default)]
    pub status_reason: Option<String>,
    #[serde(default)]
    pub tools: ToolStates,
    #[serde(default)]
    pub detections: BTreeMap<String, ToolDetection>,
    #[serde(default)]
    pub install_id: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl Target
{
    pub fn validate(&self) -> Result<()>
    {
        if self.kind == TargetKind::Wsl && self.distribution.as_deref().unwrap_or("").trim().is_empty() {
            return Err(Error::invalid(format!("WSL target {} has no distribution", self.id)));
        }
        if matches!(self.status, TargetStatus::Ready) && self.home.trim().is_empty() {
            return Err(Error::invalid(format!("target {} has no HOME", self.id)));
        }
        for (tool, state) in self.tools.iter() {
            state.validate(tool)?;
        }
        Ok(())
    }

    pub fn tool(&self, tool: ToolId) -> &ToolState
    {
        self.tools.get(tool)
    }

    pub fn tool_mut(&mut self, tool: ToolId) -> &mut ToolState
    {
        self.tools.get_mut(tool)
    }

    pub fn detection(&self, tool: ToolId) -> Option<&ToolDetection>
    {
        self.detections.get(tool.key())
    }

    pub fn is_windows_native(&self) -> bool
    {
        self.kind == TargetKind::Native
            && match self.os.as_deref() {
                Some(os) => os.eq_ignore_ascii_case("windows"),
                None => cfg!(windows),
            }
    }

    pub fn is_antigravity_gateway_unsupported(&self) -> bool
    {
        self.is_windows_native()
            || self
                .detection(ToolId::Antigravity)
                .is_some_and(|detection| detection.capability == CapabilityState::Unsupported)
    }

    pub fn set_detection(&mut self, detection: ToolDetection)
    {
        self.detections.insert(detection.tool.key().to_owned(), detection);
    }

    pub fn has_user_state(&self) -> bool
    {
        ToolId::ALL.into_iter().any(|tool| {
            let state = self.tool(tool);
            !state.profiles.is_empty() || state.active_profile_id.is_some() || state.applied.is_some()
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ToolStates
{
    #[serde(default)]
    pub antigravity: ToolState,
    #[serde(default)]
    pub codex: ToolState,
    #[serde(default)]
    pub claude_code: ToolState,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl ToolStates
{
    pub fn get(&self, tool: ToolId) -> &ToolState
    {
        match tool {
            ToolId::Antigravity => &self.antigravity,
            ToolId::Codex => &self.codex,
            ToolId::ClaudeCode => &self.claude_code,
        }
    }

    pub fn get_mut(&mut self, tool: ToolId) -> &mut ToolState
    {
        match tool {
            ToolId::Antigravity => &mut self.antigravity,
            ToolId::Codex => &mut self.codex,
            ToolId::ClaudeCode => &mut self.claude_code,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (ToolId, &ToolState)>
    {
        ToolId::ALL.into_iter().map(|tool| (tool, self.get(tool)))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ToolState
{
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub applied: Option<AppliedState>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl ToolState
{
    pub fn validate(&self, tool: ToolId) -> Result<()>
    {
        let mut ids = std::collections::BTreeSet::new();
        for profile in &self.profiles {
            if !ids.insert(profile.id.clone()) {
                return Err(Error::invalid(format!("duplicate profile id {} for {}", profile.id, tool)));
            }
            profile.validate(tool)?;
        }
        if let Some(active) = &self.active_profile_id {
            if !self.profiles.iter().any(|profile| &profile.id == active) {
                return Err(Error::invalid(format!("active profile {} does not exist for {}", active, tool)));
            }
        }
        // Orphaned `applied.profile_id` values are intentionally allowed when a
        // profile is deleted so the UI can continue reporting configuration drift.
        Ok(())
    }

    pub fn active_profile(&self) -> Option<&Profile>
    {
        let id = self.active_profile_id.as_deref()?;
        self.profiles.iter().find(|profile| profile.id == id)
    }

    pub fn profile(&self, id: &str) -> Result<&Profile>
    {
        self.profiles
            .iter()
            .find(|profile| profile.id == id)
            .ok_or_else(|| Error::ProfileNotFound(format!("profile {id}")))
    }

    pub fn profile_mut(&mut self, id: &str) -> Result<&mut Profile>
    {
        self.profiles
            .iter_mut()
            .find(|profile| profile.id == id)
            .ok_or_else(|| Error::ProfileNotFound(format!("profile {id}")))
    }

    pub fn upsert_profile(&mut self, profile: Profile) -> Result<()>
    {
        if let Some(existing) = self.profiles.iter_mut().find(|item| item.id == profile.id) {
            *existing = profile;
        } else {
            self.profiles.push(profile);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile
{
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mode: ProfileMode,
    #[serde(default)]
    pub credential_ref: Option<String>,
    #[serde(default)]
    pub antigravity: Option<AntigravityProfile>,
    #[serde(default)]
    pub codex: Option<CodexProfile>,
    #[serde(default)]
    pub claude: Option<ClaudeProfile>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl Profile
{
    pub fn validate(&self, tool: ToolId) -> Result<()>
    {
        if self.id.trim().is_empty() {
            return Err(Error::invalid("profile id must not be empty"));
        }
        if self.name.trim().is_empty() {
            return Err(Error::invalid(format!("profile {} has no name", self.id)));
        }
        match self.mode {
            ProfileMode::Official => {
                if self.credential_ref.is_some() {
                    return Err(Error::invalid(format!("official profile {} must not reference a credential", self.id)));
                }
            }
            ProfileMode::ThirdParty => {
                if self.credential_ref.as_deref().unwrap_or("").trim().is_empty() {
                    return Err(Error::invalid(format!("third-party profile {} must reference a credential", self.id)));
                }
                if let Some(reference) = &self.credential_ref {
                    validate_credential_ref(reference)?;
                }
            }
        }

        match tool {
            ToolId::Antigravity => {
                if self.mode == ProfileMode::ThirdParty {
                    let settings = self
                        .antigravity
                        .as_ref()
                        .ok_or_else(|| Error::invalid(format!("profile {} has no Antigravity settings", self.id)))?;
                    settings.validate()?;
                }
            }
            ToolId::Codex => {
                if self.mode == ProfileMode::ThirdParty {
                    let settings = self.codex.as_ref().ok_or_else(|| Error::invalid(format!("profile {} has no Codex settings", self.id)))?;
                    settings.validate()?;
                }
            }
            ToolId::ClaudeCode => {
                if self.mode == ProfileMode::ThirdParty {
                    let settings = self.claude.as_ref().ok_or_else(|| Error::invalid(format!("profile {} has no Claude settings", self.id)))?;
                    settings.validate()?;
                }
            }
        }
        Ok(())
    }

    pub fn credential_reference(&self, target_id: &str, tool: ToolId) -> Option<String>
    {
        if self.mode != ProfileMode::ThirdParty {
            return None;
        }
        self.credential_ref.clone().or_else(|| Some(credential_ref(target_id, tool, &self.id)))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AntigravityProfile
{
    pub url: String,
    #[serde(default)]
    pub wire_protocol: WireProtocol,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl AntigravityProfile
{
    pub fn validate(&self) -> Result<()>
    {
        validate_url(&self.url, true)?;
        Ok(())
    }
}

pub fn codex_provider_name(profile: &Profile) -> String
{
    let trimmed = profile.name.trim();
    if trimmed.is_empty() {
        "Akmux Provider".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodexProfile
{
    pub base_url: String,
    #[serde(default)]
    pub catalog: Option<crate::core::catalog::CodexCatalog>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl CodexProfile
{
    pub fn validate(&self) -> Result<()>
    {
        validate_url(&self.base_url, false)?;
        if let Some(catalog) = &self.catalog {
            catalog.validate()?;
        }
        Ok(())
    }

    pub fn default_model(&self) -> Option<&crate::core::catalog::CodexModel>
    {
        self.catalog.as_ref()?.default_model()
    }
}

pub const CLAUDE_MODEL_ENV_KEYS: [&str; 6] = [
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
    "CLAUDE_CODE_SUBAGENT_MODEL",
];

/// Splits an optional Claude model string into its base model name and whether
/// it carries a trailing `[1m]` (case-insensitive) 1M-context suffix.
pub fn split_claude_1m_suffix(raw: Option<&str>) -> (String, bool)
{
    let Some(mut text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return (String::new(), false);
    };
    let mut has_1m = false;
    while text.len() >= 4 && text.as_bytes()[text.len() - 4..].eq_ignore_ascii_case(b"[1m]") {
        has_1m = true;
        text = text[..text.len() - 4].trim_end();
    }
    (text.to_owned(), has_1m)
}

/// Composes a Claude model value for storage, appending `[1m]` when `enable_1m`
/// is true and the base model name is non-empty.
pub fn compose_claude_model(raw: &str, enable_1m: bool) -> Option<String>
{
    let (base, _) = split_claude_1m_suffix(Some(raw));
    if base.is_empty() {
        None
    } else if enable_1m {
        Some(format!("{base}[1m]"))
    } else {
        Some(base)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaudeProfile
{
    pub base_url: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub opus_model: Option<String>,
    #[serde(default)]
    pub sonnet_model: Option<String>,
    #[serde(default)]
    pub haiku_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fable_model: Option<String>,
    #[serde(default)]
    pub subagent_model: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl ClaudeProfile
{
    pub fn validate(&self) -> Result<()>
    {
        validate_url(&self.base_url, false)?;
        for (name, value) in self.model_entries() {
            if value.is_some_and(|value| value.trim().is_empty()) {
                return Err(Error::invalid(format!("Claude model field {name} must be unset or non-empty, not whitespace")));
            }
        }
        Ok(())
    }

    pub fn model_entries(&self) -> [(&'static str, Option<&str>); 6]
    {
        [
            ("ANTHROPIC_MODEL", self.model.as_deref()),
            ("ANTHROPIC_DEFAULT_OPUS_MODEL", self.opus_model.as_deref()),
            ("ANTHROPIC_DEFAULT_SONNET_MODEL", self.sonnet_model.as_deref()),
            ("ANTHROPIC_DEFAULT_HAIKU_MODEL", self.haiku_model.as_deref()),
            ("ANTHROPIC_DEFAULT_FABLE_MODEL", self.fable_model.as_deref()),
            ("CLAUDE_CODE_SUBAGENT_MODEL", self.subagent_model.as_deref()),
        ]
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppliedState
{
    pub profile_id: String,
    #[serde(default)]
    pub applied_at: Option<String>,
    /// SHA-256 of every native file after a successful apply, keyed by a
    /// logical file name such as `settings`, `config`, `auth` or `catalog`.
    #[serde(default)]
    pub fingerprints: BTreeMap<String, String>,
    /// Values of the fields Akmux wrote, excluding secrets. Used to tell a
    /// managed-field conflict from a harmless change to unmanaged fields.
    #[serde(default)]
    pub managed: BTreeMap<String, Value>,
    #[serde(default)]
    pub secret_presence: BTreeMap<String, bool>,
    /// SHA-256 of the secret values Akmux wrote, used to detect an external
    /// key change without storing the key itself.
    #[serde(default)]
    pub secret_digests: BTreeMap<String, String>,
    #[serde(default)]
    pub generated_files: Vec<String>,
    #[serde(default)]
    pub last_backup_id: Option<String>,
    /// Backup that contains the official Codex auth.json replaced by a
    /// third-party key. When official mode is applied again, that file is
    /// restored instead of asking the user to log in again.
    #[serde(default)]
    pub official_auth_backup_id: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolDetection
{
    pub tool: ToolId,
    #[serde(default)]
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
    pub capability: CapabilityState,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub config_paths: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probe_notes: Vec<String>,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl ToolDetection
{
    pub fn available(&self) -> bool
    {
        self.installed && !self.below_minimum
    }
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

pub fn validate_url(value: &str, require_https: bool) -> Result<()>
{
    if value.trim() != value || value.chars().any(char::is_control) {
        return Err(Error::invalid("URL must not contain leading/trailing whitespace or control characters".to_owned()));
    }
    let url = url::Url::parse(value).map_err(|error| Error::invalid(format!("invalid URL {}: {error}", redact_text(value))))?;
    match url.scheme() {
        "https" => {}
        "http" if !require_https => {}
        scheme => {
            return Err(Error::invalid(format!(
                "unsupported URL scheme {scheme}; expected https{}",
                if require_https { "" } else { " or http" }
            )))
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::invalid("URL must not contain embedded credentials".to_owned()));
    }
    if url.host_str().is_none() {
        return Err(Error::invalid("URL must contain a host".to_owned()));
    }
    Ok(())
}

pub fn credential_ref(target_id: &str, tool: ToolId, profile_id: &str) -> String
{
    format!("credential://{}/{}/{}", slug(target_id), tool.key(), slug(profile_id))
}

pub fn validate_credential_ref(reference: &str) -> Result<()>
{
    let rest = reference
        .strip_prefix("credential://")
        .ok_or_else(|| Error::invalid("credential reference must start with credential://"))?;
    let parts: Vec<_> = rest.split('/').collect();
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty() || part.contains(char::is_whitespace)) {
        return Err(Error::invalid(format!("invalid credential reference: {}", redact_text(reference))));
    }
    Ok(())
}

/// Turns a target/profile identifier into a directory and keyring-safe slug.
pub fn slug(value: &str) -> String
{
    let mut result = String::with_capacity(value.len());
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            result.push(ch);
            last_dash = false;
        } else if !last_dash {
            result.push('-');
            last_dash = true;
        }
    }
    let trimmed = result.trim_matches('-');
    if trimmed.is_empty() {
        let digest = crate::core::fingerprint::sha256_hex(value.as_bytes());
        format!("item-{}", &digest[..12])
    } else {
        trimmed.to_owned()
    }
}

pub fn now_rfc3339() -> String
{
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn split_claude_1m_handles_multibyte_utf8_safely()
    {
        assert_eq!(split_claude_1m_suffix(Some("模型")), ("模型".to_owned(), false));
        assert_eq!(split_claude_1m_suffix(Some("模型[1m]")), ("模型".to_owned(), true));
        assert_eq!(split_claude_1m_suffix(Some("模型ab[1M]")), ("模型ab".to_owned(), true));
        assert_eq!(compose_claude_model("模型", true), Some("模型[1m]".to_owned()));
        assert_eq!(compose_claude_model("模型[1m]", false), Some("模型".to_owned()));
    }

    #[test]
    fn slug_rejects_dots_and_avoids_empty_collisions()
    {
        assert_ne!(slug(".."), "..");
        assert_ne!(slug("."), ".");
        assert_eq!(slug("native:local"), "native-local");
        assert_eq!(slug("wsl:Ubuntu"), "wsl-Ubuntu");
        assert_ne!(slug("配置一"), slug("配置二"));
    }

    #[test]
    fn validate_url_rejects_controls_credentials_and_redacts_errors()
    {
        assert!(validate_url("https://api.example.com/v1", true).is_ok());
        assert!(validate_url("https://api.example.com\r\nINJECT=1", true).is_err());
        assert!(validate_url(" https://api.example.com", true).is_err());
        assert!(validate_url("https://user:pass@api.example.com", true).is_err());
        assert!(validate_url("http://api.example.com", true).is_err());
        assert!(validate_url("http://api.example.com", false).is_ok());
        let err = validate_url("not-a-url-sk-secretkey1234567890", false).unwrap_err().to_string();
        assert!(!err.contains("sk-secretkey1234567890"));
    }

    #[test]
    fn validate_credential_ref_checks_three_segments()
    {
        assert!(validate_credential_ref("credential://wsl-Ubuntu/codex/prof-1").is_ok());
        assert!(validate_credential_ref("credential://target/wsl-Ubuntu/codex/prof-1").is_err());
        assert!(validate_credential_ref("credential://wsl-Ubuntu/codex/").is_err());
    }

    #[test]
    fn is_windows_native_respects_explicit_target_os()
    {
        let base = Target {
            id: "t".to_owned(),
            kind: TargetKind::Native,
            display_name: "t".to_owned(),
            distribution: None,
            user: None,
            home: "/home/dev".to_owned(),
            os: Some("linux".to_owned()),
            arch: None,
            status: TargetStatus::Ready,
            status_reason: None,
            tools: Default::default(),
            detections: Default::default(),
            install_id: None,
            extra: Default::default(),
        };
        assert!(!base.is_windows_native());

        let mut win_native = base.clone();
        win_native.os = Some("windows".to_owned());
        assert!(win_native.is_windows_native());

        let mut wsl_win = win_native;
        wsl_win.kind = TargetKind::Wsl;
        assert!(!wsl_win.is_windows_native());
    }
}
