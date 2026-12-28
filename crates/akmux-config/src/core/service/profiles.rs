use super::{new_id, AkmuxService, ToolStatus};
use crate::adapters::adapter;
use crate::core::apply::evaluate_sync_with_desired;
use crate::core::error::{Error, Result};
use crate::core::fingerprint::sha256_hex;
use crate::core::model::{credential_ref, now_rfc3339, AppConfig, Profile, ProfileMode, SyncState, TargetStatus, ToolId};
use crate::targets::paths::TargetPaths;

impl AkmuxService
{
    pub fn status(&self, config: &AppConfig, target_id: &str, tool: ToolId) -> Result<ToolStatus>
    {
        let target = config.target(target_id)?.clone();
        let tool_state = target.tool(tool).clone();
        let paths = TargetPaths::new(&target);
        let detection = target.detection(tool).cloned();
        let mut warnings = detection.as_ref().map(|detection| detection.warnings.clone()).unwrap_or_default();
        if let Some(reason) = detection.as_ref().and_then(|detection| detection.reason.clone()) {
            if !warnings.iter().any(|warning| warning == &reason) {
                warnings.push(reason);
            }
        }
        let active_profile = tool_state.active_profile().cloned();
        let applied = tool_state.applied.clone();

        let (credential_available, desired_secret_digest) = if let Some(profile) = &active_profile {
            if profile.mode == ProfileMode::ThirdParty {
                if let Some(reference) = profile.credential_reference(target_id, tool) {
                    match self.credentials.get(&reference) {
                        Ok(Some(secret)) if !secret.is_empty() => (Some(true), Some(sha256_hex(secret.expose().as_bytes()))),
                        Ok(Some(_)) | Ok(None) => (Some(false), None),
                        Err(error) => {
                            warnings.push(format!("Credential storage could not be read: {error}"));
                            (None, None)
                        }
                    }
                } else {
                    (Some(false), None)
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let mut auth = None;
        let sync = if target.status != TargetStatus::Ready {
            SyncState::NeedsAttention {
                details: target.status_reason.clone().unwrap_or_else(|| "target is not ready".to_owned()),
            }
        } else {
            match &detection {
                None => SyncState::NeedsAttention {
                    details: "run target refresh to detect this CLI".to_owned(),
                },
                Some(detection) if !detection.installed => SyncState::NotInstalled,
                Some(detection) if detection.below_minimum => SyncState::Unsupported {
                    details: detection.reason.clone().unwrap_or_else(|| "CLI version is too old".to_owned()),
                },
                Some(detection)
                    if tool == ToolId::Antigravity
                        && active_profile.as_ref().is_some_and(|profile| profile.mode == ProfileMode::ThirdParty)
                        && target.is_antigravity_gateway_unsupported() =>
                {
                    SyncState::Unsupported {
                        details: detection
                            .reason
                            .clone()
                            .unwrap_or_else(|| "the Windows-native agy CLI does not support gateways".to_owned()),
                    }
                }
                Some(_) => {
                    let tool_adapter = adapter(tool);
                    match tool_adapter.read_native_state(&target, &paths, self.io.as_ref()) {
                        Ok(native) => match tool_adapter.parse_external_state(&target, &paths, &native) {
                            Ok(external) => {
                                auth = external.auth.clone();
                                for warning in &external.warnings {
                                    if !warnings.iter().any(|existing| existing == warning) {
                                        warnings.push(warning.clone());
                                    }
                                }
                                if let Some(profile) = &active_profile {
                                    if profile.mode == ProfileMode::ThirdParty && credential_available == Some(false) {
                                        warnings.push("This third-party profile has no key in credential storage.".to_owned());
                                    }
                                }
                                evaluate_sync_with_desired(Some(tool), &tool_state, &external, desired_secret_digest.as_deref())
                            }
                            Err(error) => SyncState::Corrupt { details: error.to_string() },
                        },
                        Err(error) => SyncState::Corrupt { details: error.to_string() },
                    }
                }
            }
        };

        Ok(ToolStatus {
            tool,
            detection,
            active_profile,
            applied,
            sync,
            auth,
            warnings,
            config_paths: paths.for_tool(tool).into_iter().map(|path| path.native).collect(),
            credential_available,
        })
    }

    pub fn profile_credential_available(&self, target_id: &str, tool: ToolId, profile: &Profile) -> Option<bool>
    {
        if profile.mode != ProfileMode::ThirdParty {
            return None;
        }
        let reference = profile.credential_reference(target_id, tool)?;
        match self.credentials.get(&reference) {
            Ok(Some(secret)) => Some(!secret.is_empty()),
            Ok(None) => Some(false),
            Err(_) => None,
        }
    }

    pub fn save_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, mut profile: Profile, make_active: bool) -> Result<Profile>
    {
        if profile.id.trim().is_empty() {
            profile.id = new_id();
        }
        profile.name = profile.name.trim().to_owned();
        if profile.name.is_empty() {
            return Err(Error::invalid("profile name must not be empty"));
        }
        profile.credential_ref = match profile.mode {
            ProfileMode::Official => None,
            ProfileMode::ThirdParty => Some(
                profile
                    .credential_ref
                    .clone()
                    .filter(|reference| !reference.trim().is_empty())
                    .unwrap_or_else(|| credential_ref(target_id, tool, &profile.id)),
            ),
        };
        normalize_profile(&mut profile, tool);
        if profile.created_at.is_none() {
            profile.created_at = Some(now_rfc3339());
        }
        profile.updated_at = Some(now_rfc3339());
        profile.validate(tool)?;

        let mut updated = config.clone();
        let old_third_party_ref = if profile.mode == ProfileMode::Official {
            updated
                .target(target_id)?
                .tool(tool)
                .profiles
                .iter()
                .find(|existing| existing.id == profile.id && existing.mode == ProfileMode::ThirdParty)
                .and_then(|existing| existing.credential_reference(target_id, tool))
        } else {
            None
        };
        let target = updated.target_mut(target_id)?;
        let state = target.tool_mut(tool);
        state.upsert_profile(profile.clone())?;
        if make_active {
            state.active_profile_id = Some(profile.id.clone());
        }
        self.store.save(&updated)?;
        *config = updated;
        if let Some(old_ref) = old_third_party_ref {
            let _ = self.credentials.delete(&old_ref);
        }
        Ok(profile)
    }

    pub fn delete_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<()>
    {
        let mut updated = config.clone();
        let target = updated.target_mut(target_id)?;
        let state = target.tool_mut(tool);
        let credential_reference = state
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .and_then(|profile| profile.credential_reference(target_id, tool));
        let original_len = state.profiles.len();
        state.profiles.retain(|profile| profile.id != profile_id);
        if state.profiles.len() == original_len {
            return Err(Error::ProfileNotFound(profile_id.to_owned()));
        }
        if state.active_profile_id.as_deref() == Some(profile_id) {
            state.active_profile_id = None;
        }
        self.store.save(&updated)?;
        *config = updated;
        if let Some(reference) = credential_reference {
            // Best effort after config commit succeeds: a credential left behind
            // is less harmful than a profile that cannot be removed because the keyring is locked.
            let _ = self.credentials.delete(&reference);
        }
        Ok(())
    }

    pub fn set_active_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<()>
    {
        let mut updated = config.clone();
        let target = updated.target_mut(target_id)?;
        let state = target.tool_mut(tool);
        state.profile(profile_id)?;
        state.active_profile_id = Some(profile_id.to_owned());
        self.store.save(&updated)?;
        *config = updated;
        Ok(())
    }

    pub fn set_secret(&self, config: &AppConfig, target_id: &str, tool: ToolId, profile_id: &str, secret: &str) -> Result<String>
    {
        if secret.trim().is_empty() {
            return Err(Error::invalid("key must not be empty"));
        }
        let profile = config.target(target_id)?.tool(tool).profile(profile_id)?;
        if profile.mode != ProfileMode::ThirdParty {
            return Err(Error::invalid("official profiles do not store a key"));
        }
        let reference = profile
            .credential_reference(target_id, tool)
            .ok_or_else(|| Error::MissingCredential(profile_id.to_owned()))?;
        self.credentials.set(&reference, secret)?;
        Ok(reference)
    }

    pub fn delete_secret(&self, config: &AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<()>
    {
        let profile = config.target(target_id)?.tool(tool).profile(profile_id)?;
        if let Some(reference) = profile.credential_reference(target_id, tool) {
            self.credentials.delete(&reference)?;
        }
        Ok(())
    }

    pub fn probe_credentials(&self) -> Result<()>
    {
        self.credentials.probe()?;
        Ok(())
    }
}

fn normalize_profile(profile: &mut Profile, tool: ToolId)
{
    match tool {
        ToolId::Antigravity => {
            if let Some(settings) = &mut profile.antigravity {
                settings.url = settings.url.trim().to_owned();
            }
            profile.codex = None;
            profile.pi = None;
        }
        ToolId::Codex => {
            if let Some(settings) = &mut profile.codex {
                settings.base_url = settings.base_url.trim().to_owned();
            }
            profile.antigravity = None;
            profile.pi = None;
        }
        ToolId::Pi => {
            if let Some(settings) = &mut profile.pi {
                settings.provider_id = settings.provider_id.trim().to_owned();
                settings.base_url = settings.base_url.trim().to_owned();
                settings.api = settings.api.trim().to_owned();
            }
            profile.antigravity = None;
            profile.codex = None;
        }
    }
}
