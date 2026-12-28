use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use super::{CapabilityState, Language, LinuxTitlebarStyle, Profile, TargetKind, TargetStatus, ThemeModePreference, ToolId, CONFIG_SCHEMA_VERSION};
use crate::core::error::{Error, Result};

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
    #[serde(default, deserialize_with = "deserialize_known_detections")]
    pub detections: BTreeMap<String, ToolDetection>,
    #[serde(default)]
    pub install_id: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

/// Deserializes `Target.detections` while gracefully skipping legacy removed tools
/// (such as v2 `claude_code` entries) so existing `config.json` files never fail to load.
fn deserialize_known_detections<'de, D>(deserializer: D) -> std::result::Result<BTreeMap<String, ToolDetection>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw: BTreeMap<String, Value> = BTreeMap::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    for (k, v) in raw {
        if let Ok(det) = serde_json::from_value::<ToolDetection>(v) {
            out.insert(k, det);
        }
    }
    Ok(out)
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
    pub pi: ToolState,
    /// Preserves unknown fields (including legacy v2 `claude_code` sections)
    /// without failing load or mutating unrelated configuration data.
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
            ToolId::Pi => &self.pi,
        }
    }

    pub fn get_mut(&mut self, tool: ToolId) -> &mut ToolState
    {
        match tool {
            ToolId::Antigravity => &mut self.antigravity,
            ToolId::Codex => &mut self.codex,
            ToolId::Pi => &mut self.pi,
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
