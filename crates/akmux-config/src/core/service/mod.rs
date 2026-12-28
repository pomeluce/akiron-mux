mod apply_ops;
mod backup_import;
mod profiles;
mod types;

pub use types::{ApplyPreview, PreviewChange, PreviewFile, PreviewSecretChange, RestoreOutcome, ToolApplyResult, ToolStatus};

use serde_json::Map;
use std::path::PathBuf;
use std::sync::Arc;

use crate::core::backup::BackupManager;
use crate::core::command::{CommandRunner, LocalCommandRunner};
use crate::core::config::ConfigStore;
use crate::core::credentials::{CredentialStore, OsCredentialStore};
use crate::core::diagnostics;
use crate::core::error::{Error, Result};
use crate::core::model::{AppConfig, Profile, ProfileMode, Target, TargetStatus, ToolId};
use crate::core::redaction::{redact_path, redact_text};
use crate::targets::discovery;
use crate::targets::io::{LocalTargetIo, TargetIo};

pub struct AkmuxService
{
    pub(super) store: ConfigStore,
    pub(super) credentials: Arc<dyn CredentialStore>,
    pub(super) io: Arc<dyn TargetIo>,
    pub(super) runner: Arc<dyn CommandRunner>,
    pub(super) backups: BackupManager,
}

impl AkmuxService
{
    pub fn open_default() -> Result<Self>
    {
        let store = ConfigStore::open_default()?;
        let credentials: Arc<dyn CredentialStore> = Arc::new(OsCredentialStore::new());
        let io: Arc<dyn TargetIo> = Arc::new(LocalTargetIo);
        let runner: Arc<dyn CommandRunner> = Arc::new(LocalCommandRunner);
        Ok(Self::new(store, credentials, io, runner))
    }

    pub fn new(store: ConfigStore, credentials: Arc<dyn CredentialStore>, io: Arc<dyn TargetIo>, runner: Arc<dyn CommandRunner>) -> Self
    {
        let backups = BackupManager::new(store.backups_dir(), credentials.clone());
        Self {
            store,
            credentials,
            io,
            runner,
            backups,
        }
    }

    pub fn store(&self) -> &ConfigStore
    {
        &self.store
    }

    pub fn config_path(&self) -> PathBuf
    {
        self.store.config_path()
    }

    pub fn credentials(&self) -> &dyn CredentialStore
    {
        self.credentials.as_ref()
    }

    pub fn backups(&self) -> &BackupManager
    {
        &self.backups
    }

    pub fn load(&self) -> Result<AppConfig>
    {
        self.store.load()
    }

    pub fn save(&self, config: &AppConfig) -> Result<()>
    {
        self.store.save(config)
    }

    pub fn collect_target_refresh(&self, config: &AppConfig, options: discovery::RefreshOptions) -> discovery::DiscoveryResult
    {
        discovery::collect_target_refresh(config, options, self.runner.clone(), self.io.as_ref())
    }

    pub fn apply_target_refresh(&self, config: &mut AppConfig, discovered: discovery::DiscoveryResult) -> Result<Vec<String>>
    {
        let warnings = discovery::apply_target_refresh(config, discovered);
        self.store.save(config)?;
        Ok(warnings)
    }

    pub fn refresh_targets(&self, config: &mut AppConfig) -> Result<Vec<String>>
    {
        let discovered = self.collect_target_refresh(config, discovery::RefreshOptions::default());
        self.apply_target_refresh(config, discovered)
    }

    pub fn export_diagnostics(&self, config: &AppConfig) -> Result<PathBuf>
    {
        diagnostics::export(&self.store, config)
    }

    pub fn set_ui_preferences(&self, config: &mut AppConfig, ui: crate::core::model::UiSettings) -> Result<()>
    {
        let mut updated = config.clone();
        updated.ui = ui;
        self.store.save(&updated)?;
        *config = updated;
        Ok(())
    }
}

pub(super) fn require_ready_target(config: &AppConfig, target_id: &str) -> Result<Target>
{
    let target = config.target(target_id)?.clone();
    if target.status != TargetStatus::Ready || target.home.trim().is_empty() {
        return Err(Error::Unsupported {
            target: target.display_name,
            tool: "Akmux".to_owned(),
            reason: target.status_reason.unwrap_or_else(|| "target is not ready".to_owned()),
        });
    }
    Ok(target)
}

pub fn new_id() -> String
{
    uuid::Uuid::new_v4().to_string()
}

pub fn blank_profile(tool: ToolId, name: impl Into<String>, mode: ProfileMode) -> Profile
{
    let id = new_id();
    let mut profile = Profile {
        id,
        name: name.into(),
        mode,
        credential_ref: None,
        antigravity: None,
        codex: None,
        pi: None,
        created_at: None,
        updated_at: None,
        extra: Map::new(),
    };
    match tool {
        ToolId::Antigravity => {
            profile.antigravity = Some(crate::core::model::AntigravityProfile {
                url: "https://".to_owned(),
                wire_protocol: Default::default(),
                extra: Map::new(),
            });
        }
        ToolId::Codex => {
            profile.codex = Some(crate::core::model::CodexProfile {
                base_url: "https://".to_owned(),
                catalog: None,
                extra: Map::new(),
            });
        }
        ToolId::Pi => {
            profile.pi = Some(crate::core::model::PiProfile {
                provider_id: crate::adapters::pi::MANAGED_PI_PROVIDER_ID.to_owned(),
                base_url: "https://".to_owned(),
                api: "openai-responses".to_owned(),
                models: Vec::new(),
                extra: Map::new(),
            });
        }
    }
    profile
}

/// Renders a redacted, human-readable status summary used by the GUI and by
/// diagnostic exports.
pub fn status_summary(config: &AppConfig, target_id: &str, tool: ToolId) -> Option<String>
{
    let target = config.target(target_id).ok()?;
    let state = target.tool(tool);
    let active = state.active_profile_id.as_deref().unwrap_or("-");
    let applied = state.applied.as_ref().map(|applied| applied.profile_id.as_str()).unwrap_or("-");
    let detection = target.detection(tool);
    let version = detection.and_then(|detection| detection.version.as_deref()).unwrap_or("-");
    Some(redact_text(&format!(
        "{} | active={} | applied={} | version={} | home={}",
        target.display_name,
        active,
        applied,
        version,
        redact_path(std::path::Path::new(&target.home), dirs::home_dir().as_deref())
    )))
}
