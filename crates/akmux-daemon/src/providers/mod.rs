//! Host-local Provider Configuration bridge (`spec.md` §10, §12.2).
//!
//! Wraps `akmux-config::AkmuxService` behind a single per-Host interface,
//! supporting:
//! - OS Keyring (`OsCredentialStore`) on desktop Hosts;
//! - Headless AES-256-GCM **Host Vault** (`vault.enc`) with fail-closed lock state;
//! - Transient **Client-Brokered Apply** (`OverlayCredentialStore`) without writing
//!   third-party secrets to remote Host storage.

mod mapping;
mod ops;
pub(crate) mod quota;
#[cfg(test)]
mod tests;

pub(crate) use quota::{query_official_quotas, OfficialQuotaCache};

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use akmux_config::adapters::AuthKind;
use akmux_config::core::command::LocalCommandRunner;
use akmux_config::core::config::ConfigStore;
use akmux_config::core::credentials::{CredentialStore, HostVaultCredentialStore, OsCredentialStore, OverlayCredentialStore, SecretString};
use akmux_config::core::model::{AppConfig, CapabilityState, Target, ToolId};
use akmux_config::core::service::AkmuxService;
use akmux_config::targets::discovery;
use akmux_config::targets::exec::TargetExecutor;
use akmux_config::targets::io::LocalTargetIo;
use akmux_protocol::*;

use crate::storage::DaemonStorage;
use mapping::{map_config_err, profile_to_dto, sync_to_dto};

pub(super) enum ServiceHandle<'a>
{
    Borrowed(&'a AkmuxService),
    Owned(AkmuxService),
}

impl std::ops::Deref for ServiceHandle<'_>
{
    type Target = AkmuxService;

    fn deref(&self) -> &Self::Target
    {
        match self {
            Self::Borrowed(svc) => svc,
            Self::Owned(svc) => svc,
        }
    }
}

pub struct ProviderManager
{
    host_id: HostId,
    store_dir: PathBuf,
    storage: Option<DaemonStorage>,
    vault: Option<HostVaultCredentialStore>,
    credentials: Arc<dyn CredentialStore>,
    pub(super) service: AkmuxService,
    pub(super) config: Mutex<AppConfig>,
    pub(super) target_id: String,
    vault_mode: HostVaultMode,
}

impl ProviderManager
{
    /// Opens the ProviderManager backed directly by `DaemonStorage` SQLite DB (`#18`),
    /// never reading or writing legacy `~/.config/akmux/config.json`.
    pub fn open_for_host_with_storage(host_id: impl Into<HostId>, backup_dir: PathBuf, storage: DaemonStorage, use_host_vault: bool) -> Result<Self, RpcError>
    {
        let host_id = host_id.into();
        let store = ConfigStore::new_without_config_file(&backup_dir);
        let (credentials, vault, vault_mode): (Arc<dyn CredentialStore>, Option<HostVaultCredentialStore>, HostVaultMode) = if use_host_vault {
            let v = init_host_vault(&backup_dir);
            (Arc::new(v.clone()), Some(v), HostVaultMode::HostVault)
        } else {
            (Arc::new(OsCredentialStore::new()), None, HostVaultMode::OsKeyring)
        };
        let service = AkmuxService::new(store, credentials.clone(), Arc::new(LocalTargetIo), Arc::new(LocalCommandRunner));
        let mut config = match storage.load_provider_config_json() {
            Ok(Some(raw)) if !raw.trim().is_empty() => {
                serde_json::from_str::<AppConfig>(&raw).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("stored provider config JSON is corrupted: {e}")))?
            }
            Ok(_) => AppConfig::default(),
            Err(e) => return Err(RpcError::new(RpcErrorCode::Internal, format!("failed to load provider config from DB: {e}"))),
        };
        let target_id = ensure_local_target(&mut config);
        if let Ok(raw) = serde_json::to_string(&config) {
            let _ = storage.save_provider_config_json(&raw);
        }
        Ok(Self {
            host_id,
            store_dir: backup_dir,
            storage: Some(storage),
            vault,
            credentials,
            service,
            config: Mutex::new(config),
            target_id,
            vault_mode,
        })
    }

    #[cfg(test)]
    pub fn open_for_host(host_id: impl Into<HostId>, config_dir: PathBuf, use_host_vault: bool) -> Result<Self, RpcError>
    {
        let host_id = host_id.into();
        let store = ConfigStore::new(&config_dir);
        let (credentials, vault, vault_mode): (Arc<dyn CredentialStore>, Option<HostVaultCredentialStore>, HostVaultMode) = if use_host_vault {
            let v = init_host_vault(&config_dir);
            (Arc::new(v.clone()), Some(v), HostVaultMode::HostVault)
        } else {
            (Arc::new(OsCredentialStore::new()), None, HostVaultMode::OsKeyring)
        };
        Self::with_backends(host_id, config_dir, store, credentials, vault, vault_mode)
    }

    pub fn with_backends(
        host_id: HostId,
        store_dir: PathBuf,
        store: ConfigStore,
        credentials: Arc<dyn CredentialStore>,
        vault: Option<HostVaultCredentialStore>,
        vault_mode: HostVaultMode,
    ) -> Result<Self, RpcError>
    {
        let service = AkmuxService::new(store, credentials.clone(), Arc::new(LocalTargetIo), Arc::new(LocalCommandRunner));
        let mut config = service.load().map_err(map_config_err)?;
        let target_id = ensure_local_target(&mut config);
        Ok(Self {
            host_id,
            store_dir,
            storage: None,
            vault,
            credentials,
            service,
            config: Mutex::new(config),
            target_id,
            vault_mode,
        })
    }

    pub(super) fn persist_config_to_db(&self, cfg: &AppConfig) -> Result<(), RpcError>
    {
        if let Some(storage) = &self.storage {
            let raw = serde_json::to_string(cfg).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            storage.save_provider_config_json(&raw).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        }
        Ok(())
    }

    pub fn vault_status(&self) -> HostVaultStatus
    {
        match &self.vault {
            Some(v) => HostVaultStatus {
                mode: HostVaultMode::HostVault,
                unlocked: v.is_unlocked(),
                detail: if v.is_unlocked() {
                    None
                } else {
                    Some("Host Vault is locked; unlock via AKMUX_VAULT_KEY_FILE, UnlockHostVault RPC, or Client-Brokered Apply.".into())
                },
            },
            None => HostVaultStatus {
                mode: self.vault_mode,
                unlocked: self.credentials.availability().is_ok(),
                detail: self.credentials.availability().err().map(|e| e.to_string()),
            },
        }
    }

    pub fn unlock_vault(&self, key_base64: &str) -> Result<HostVaultStatus, RpcError>
    {
        let Some(vault) = &self.vault else {
            return Ok(self.vault_status());
        };
        vault
            .unlock_from_base64(key_base64)
            .map_err(|e| RpcError::new(RpcErrorCode::Unauthorized, e.to_string()).with_diagnostic(DiagnosticCode::HostVaultLocked))?;
        Ok(self.vault_status())
    }

    pub fn list_snapshots(
        &self,
        refresh_detection: bool,
        active_turns_by_agent: impl Fn(AgentKind) -> u32,
        is_enabled: impl Fn(AgentKind) -> bool,
    ) -> Result<Vec<AgentProviderSnapshot>, RpcError>
    {
        let mut cfg = self.config.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "config lock poisoned"))?;
        if refresh_detection || cfg.target(&self.target_id).ok().and_then(|t| t.detection(ToolId::Codex)).is_none() {
            if let Some(target) = cfg.targets.iter_mut().find(|t| t.id == self.target_id) {
                let runner = Arc::new(LocalCommandRunner);
                let executor = TargetExecutor::for_target(target, runner);
                for tool in ToolId::ALL {
                    let detection = discovery::detect_tool(target, tool, &executor, &LocalTargetIo);
                    target.set_detection(detection);
                }
            }
        }

        let mut snapshots = Vec::new();
        for agent in AgentKind::ALL {
            let tool = ToolId::from(agent);
            let status = self.service.status(&cfg, &self.target_id, tool).map_err(map_config_err)?;
            let target = cfg.target(&self.target_id).map_err(map_config_err)?;
            let tool_state = target.tool(tool);
            let profiles = tool_state
                .profiles
                .iter()
                .map(|p| {
                    let has_saved_secret = p
                        .credential_reference(&self.target_id, tool)
                        .and_then(|r| self.credentials.get(&r).ok().flatten())
                        .is_some_and(|s| !s.is_empty());
                    profile_to_dto(p, has_saved_secret)
                })
                .collect();

            let detection_dto = status
                .detection
                .as_ref()
                .map(|d| {
                    let mut codes = Vec::new();
                    if !d.installed {
                        codes.push(DiagnosticCode::CliNotFound);
                    } else if d.below_minimum {
                        codes.push(DiagnosticCode::CliVersionBelowMinimum);
                    }
                    if d.capability == CapabilityState::Unsupported {
                        codes.push(DiagnosticCode::AntigravityGatewayUnsupportedWindows);
                    }
                    ProviderDetectionDto {
                        installed: d.installed,
                        version: d.version.clone(),
                        executable: d.executable.clone(),
                        below_minimum: d.below_minimum,
                        minimum_version: d.minimum_version.clone(),
                        gateway_supported: d.capability != CapabilityState::Unsupported,
                        warnings: d.warnings.clone(),
                        warning_codes: codes,
                        config_paths: d.config_paths.clone(),
                    }
                })
                .unwrap_or_default();

            snapshots.push(AgentProviderSnapshot {
                host_id: self.host_id.clone(),
                agent,
                detection: detection_dto,
                sync: sync_to_dto(&status.sync),
                auth: status.auth.map(|a| ProviderAuthStateDto {
                    kind: match a.kind {
                        AuthKind::Missing => ProviderAuthKind::Missing,
                        AuthKind::Official => ProviderAuthKind::Official,
                        AuthKind::AkmuxThirdParty => ProviderAuthKind::AkmuxThirdParty,
                        AuthKind::Unknown => ProviderAuthKind::Unknown,
                    },
                    present: a.present,
                }),
                active_profile_id: tool_state.active_profile_id.clone(),
                profiles,
                warnings: status.warnings,
                active_turn_count: active_turns_by_agent(agent),
                enabled: is_enabled(agent),
            });
        }
        Ok(snapshots)
    }

    pub fn save_browser_password_secret(&self, password_id: &str, secret: &str) -> Result<(), RpcError>
    {
        let reference = format!("credential://akmux/browser-password/{password_id}");
        self.credentials
            .set(&reference, secret)
            .map_err(|e| RpcError::new(RpcErrorCode::VaultLocked, format!("failed to store browser password securely: {e}")))
    }

    pub fn get_browser_password_secret(&self, password_id: &str) -> Result<String, RpcError>
    {
        let reference = format!("credential://akmux/browser-password/{password_id}");
        self.credentials
            .get(&reference)
            .map_err(|e| RpcError::new(RpcErrorCode::VaultLocked, format!("failed to read browser password: {e}")))?
            .map(|s| s.expose().to_owned())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "browser password secret not found"))
    }

    pub fn delete_browser_password_secret(&self, password_id: &str)
    {
        let reference = format!("credential://akmux/browser-password/{password_id}");
        let _ = self.credentials.delete(&reference);
    }

    pub(super) fn ensure_tool_detected(&self, cfg: &mut AppConfig, tool: ToolId)
    {
        if cfg.target(&self.target_id).ok().and_then(|t| t.detection(tool)).is_none() {
            if let Some(target) = cfg.targets.iter_mut().find(|t| t.id == self.target_id) {
                let runner = Arc::new(LocalCommandRunner);
                let executor = TargetExecutor::for_target(target, runner);
                let detection = discovery::detect_tool(target, tool, &executor, &LocalTargetIo);
                target.set_detection(detection);
            }
        }
    }

    pub(super) fn service_for_secret(&self, cfg: &AppConfig, tool: ToolId, profile_id: &str, transient: Option<TransientSecretPayload>) -> Result<ServiceHandle<'_>, RpcError>
    {
        if let Some(secret) = transient.filter(|s| !s.value.is_empty()) {
            if secret.value.contains('•') || secret.value.trim() == "••••••••••••" {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "refusing to use masked secret placeholder as transient credential",
                ));
            }
            let profile = cfg
                .target(&self.target_id)
                .map_err(map_config_err)?
                .tool(tool)
                .profile(profile_id)
                .map_err(map_config_err)?;
            let cred_ref = profile
                .credential_reference(&self.target_id, tool)
                .unwrap_or_else(|| akmux_config::core::model::credential_ref(&self.target_id, tool, profile_id));
            let overlay: Arc<dyn CredentialStore> = Arc::new(OverlayCredentialStore::new(self.credentials.clone(), cred_ref, SecretString::new(secret.value)));
            let store = if self.storage.is_some() {
                ConfigStore::new_without_config_file(&self.store_dir)
            } else {
                ConfigStore::new(&self.store_dir)
            };
            Ok(ServiceHandle::Owned(AkmuxService::new(
                store,
                overlay,
                Arc::new(LocalTargetIo),
                Arc::new(LocalCommandRunner),
            )))
        } else {
            Ok(ServiceHandle::Borrowed(&self.service))
        }
    }
}

fn init_host_vault(dir: &std::path::Path) -> HostVaultCredentialStore
{
    let vault_path = dir.join("vault.enc");
    let v = HostVaultCredentialStore::new(&vault_path);
    if let Ok(key_file) = std::env::var("AKMUX_VAULT_KEY_FILE") {
        let trimmed = key_file.trim();
        if !trimmed.is_empty() {
            let _ = v.unlock_from_key_file(std::path::Path::new(trimmed));
            return v;
        }
    }
    let require_manual = std::env::var("AKMUX_VAULT_REQUIRE_MANUAL_UNLOCK")
        .ok()
        .is_some_and(|raw| matches!(raw.trim(), "1" | "true" | "TRUE" | "yes" | "YES"));
    if require_manual {
        return v;
    }
    let default_key_file = dir.join("vault.key");
    if default_key_file.exists() {
        let _ = v.unlock_from_key_file(&default_key_file);
    } else if !vault_path.exists() {
        if let Ok(key) = akmux_config::core::credentials::random_key() {
            let encoded = akmux_config::core::credentials::encode_key(&key);
            if akmux_config::core::files::write_atomic_internal(&default_key_file, encoded.as_bytes(), true).is_ok() {
                let _ = v.unlock_from_base64(&encoded);
            }
        }
    }
    v
}

fn ensure_local_target(config: &mut AppConfig) -> String
{
    if let Some(existing) = config.targets.iter().find(|t| t.id == "native:local") {
        return existing.id.clone();
    }
    let native: Target = discovery::native_target();
    let id = native.id.clone();
    config.targets.push(native);
    id
}
