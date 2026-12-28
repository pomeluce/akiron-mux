use super::{require_ready_target, AkmuxService, ApplyPreview, PreviewChange, PreviewFile, PreviewSecretChange, ToolApplyResult};
use crate::adapters::{adapter, PlanContext};
use crate::core::apply::{evaluate_sync_with_desired, load_official_auth_restore, Applier, ApplyOptions, ApplyOutcome, ApplyRequest};
use crate::core::error::{Error, Result};
use crate::core::fingerprint::sha256_hex;
use crate::core::model::{AppConfig, ProfileMode, ToolId};
use crate::core::redaction::redact_text;
use crate::targets::exec::TargetExecutor;
use crate::targets::paths::TargetPaths;

impl AkmuxService
{
    pub fn preview_profile(&self, config: &AppConfig, target_id: &str, tool: ToolId, profile_id: &str) -> Result<ApplyPreview>
    {
        let target = require_ready_target(config, target_id)?;
        let tool_state = target.tool(tool).clone();
        let profile = tool_state.profile(profile_id)?.clone();
        profile.validate(tool)?;
        let paths = TargetPaths::new(&target);
        let tool_adapter = adapter(tool);
        let native = tool_adapter.read_native_state(&target, &paths, self.io.as_ref())?;
        let external = tool_adapter.parse_external_state(&target, &paths, &native)?;
        let active_secret_digest = tool_state
            .active_profile()
            .filter(|active| active.mode == ProfileMode::ThirdParty)
            .and_then(|active| active.credential_reference(target_id, tool))
            .and_then(|reference| self.credentials.get(&reference).ok().flatten())
            .map(|secret| sha256_hex(secret.expose().as_bytes()));
        let sync = evaluate_sync_with_desired(Some(tool), &tool_state, &external, active_secret_digest.as_deref());
        let mut warnings = Vec::new();

        let secret = if profile.mode == ProfileMode::ThirdParty {
            let reference = profile
                .credential_reference(target_id, tool)
                .ok_or_else(|| Error::MissingCredential(profile_id.to_owned()))?;
            match self.credentials.get(&reference) {
                Ok(Some(secret)) => Some(secret),
                Ok(None) => {
                    warnings.push("No key is saved for this profile; the preview uses a placeholder key.".to_owned());
                    Some(crate::core::credentials::SecretString::new("akmux-preview-placeholder"))
                }
                Err(error) => {
                    warnings.push(format!("Credential storage could not be read: {error}"));
                    Some(crate::core::credentials::SecretString::new("akmux-preview-placeholder"))
                }
            }
        } else {
            None
        };

        let official_auth_restore = load_official_auth_restore(&self.backups, target_id, tool, &profile, &tool_state, &external)?;

        let context = PlanContext {
            target: &target,
            paths: &paths,
            tool_state: &tool_state,
            native: &native,
            external: &external,
            secret,
            official_auth_restore,
        };
        let plan = tool_adapter.plan(&context, &profile)?;

        let mut files = Vec::new();
        for write in &plan.writes {
            files.push(PreviewFile {
                logical_name: write.logical_name.clone(),
                native_path: write.path.native.clone(),
                action: "write",
            });
        }
        for removal in &plan.removals {
            files.push(PreviewFile {
                logical_name: removal.logical_name.clone(),
                native_path: removal.path.native.clone(),
                action: "remove",
            });
        }

        let mut change_keys: std::collections::BTreeSet<&String> = external.managed.keys().collect();
        change_keys.extend(plan.expected.managed.keys());
        let mut managed_changes = Vec::new();
        for key in change_keys {
            let current = external.value(key);
            let desired = plan.expected.managed.get(key).cloned().unwrap_or(serde_json::Value::Null);
            if current != desired {
                managed_changes.push(PreviewChange {
                    field: key.clone(),
                    current: preview_value(&current),
                    desired: preview_value(&desired),
                });
            }
        }

        let mut secret_keys: std::collections::BTreeSet<&String> = external.secret_presence.keys().collect();
        secret_keys.extend(plan.expected.secret_presence.keys());
        let mut secret_changes = Vec::new();
        for key in secret_keys {
            let current_present = external.secret_presence.get(key).copied().unwrap_or(false);
            let desired_present = plan.expected.secret_presence.get(key).copied().unwrap_or(false);
            if current_present != desired_present {
                secret_changes.push(PreviewSecretChange {
                    field: key.clone(),
                    current_present,
                    desired_present,
                });
            }
        }

        warnings.extend(plan.warnings);
        Ok(ApplyPreview {
            tool,
            profile_id: profile.id,
            files,
            managed_changes,
            secret_changes,
            warnings,
            sync,
        })
    }

    pub fn apply_profile(&self, config: &mut AppConfig, target_id: &str, tool: ToolId, profile_id: &str, options: ApplyOptions) -> Result<ApplyOutcome>
    {
        let target = config.target(target_id)?.clone();
        let tool_state = target.tool(tool).clone();
        let profile = tool_state.profile(profile_id)?.clone();
        let executor = TargetExecutor::for_target(&target, self.runner.clone());
        let applier = Applier {
            io: self.io.as_ref(),
            executor: &executor,
            credentials: self.credentials.as_ref(),
            backups: &self.backups,
        };
        let request = ApplyRequest {
            target: &target,
            tool,
            profile: &profile,
            tool_state: &tool_state,
            options,
        };
        applier.apply(request, |applied| {
            let mut updated = config.clone();
            let target = updated.target_mut(target_id)?;
            let state = target.tool_mut(tool);
            state.active_profile_id = Some(profile_id.to_owned());
            state.applied = Some(applied.clone());
            self.store.save(&updated)?;
            *config = updated;
            Ok(())
        })
    }

    pub fn apply_all_for_target(&self, config: &mut AppConfig, target_id: &str, options: ApplyOptions) -> Vec<ToolApplyResult>
    {
        let target = match config.target(target_id) {
            Ok(target) => target.clone(),
            Err(_) => {
                return ToolId::ALL
                    .into_iter()
                    .map(|tool| ToolApplyResult {
                        tool,
                        result: Err(Error::TargetNotFound(target_id.to_owned())),
                    })
                    .collect()
            }
        };
        let mut results = Vec::new();
        for tool in ToolId::ALL {
            let profile_id = target.tool(tool).active_profile_id.clone();
            let Some(profile_id) = profile_id else {
                continue;
            };
            let result = self.apply_profile(config, target_id, tool, &profile_id, options.clone());
            results.push(ToolApplyResult { tool, result });
        }
        results
    }
}

fn preview_value(value: &serde_json::Value) -> String
{
    match value {
        serde_json::Value::Null => "absent".to_owned(),
        serde_json::Value::String(text) => redact_text(text),
        other => redact_text(&other.to_string()),
    }
}
