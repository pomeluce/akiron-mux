use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::adapters::{
    backup_input, fingerprint_for, missing_fingerprint, parse_json_object, read_file, required_secret, serialize_json, verify_common, ApplyPlan, AuthKind, AuthState,
    ExternalState, NativeState, PlanContext, PlannedWrite, ToolAdapter, VerificationResult,
};
use crate::core::error::{Error, Result};
use crate::core::model::{Profile, ProfileMode, Target, TargetKind, ToolId, WireProtocol};
use crate::targets::io::TargetIo;
use crate::targets::paths::{host_path_for_native, join_native, TargetPaths};

pub static ANTIGRAVITY_ADAPTER: AntigravityAdapter = AntigravityAdapter;

pub struct AntigravityAdapter;

impl AntigravityAdapter
{
    fn managed_values(gateway: Option<&Map<String, Value>>) -> std::collections::BTreeMap<String, Value>
    {
        let mut managed = std::collections::BTreeMap::new();
        for key in ["enabled", "url", "wireProtocol"] {
            managed.insert(format!("gateway.{key}"), gateway.and_then(|gateway| gateway.get(key)).cloned().unwrap_or(Value::Null));
        }
        managed
    }
}

fn official_auth_paths(target: &Target) -> Vec<PathBuf>
{
    let mut paths = Vec::new();
    let home = target.home.trim_end_matches(['/', '\\']);
    if !home.is_empty() {
        let mut rels = vec![
            ".config/antigravity/credential-user-scope",
            ".gemini/antigravity-cli/antigravity-oauth-token",
            ".gemini/oauth_creds.json",
            ".gemini/google_accounts.json",
            ".antigravity/auth.json",
        ];
        match target.os.as_deref() {
            Some("macos") => {
                rels.push("Library/Application Support/Antigravity/credential-user-scope");
                rels.push("Library/Application Support/antigravity/credential-user-scope");
            }
            Some("windows") => {
                rels.push("AppData/Roaming/Antigravity/credential-user-scope");
                rels.push("AppData/Roaming/antigravity/credential-user-scope");
            }
            _ => {}
        }
        for rel in rels {
            let native = join_native(home, rel);
            paths.push(host_path_for_native(target, &native));
        }
    }
    if target.kind == TargetKind::Native {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            paths.push(PathBuf::from(xdg).join("antigravity").join("credential-user-scope"));
        }
        if target.os.as_deref() == Some("windows") {
            if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
                let appdata = PathBuf::from(appdata);
                paths.push(appdata.join("Antigravity").join("credential-user-scope"));
                paths.push(appdata.join("antigravity").join("credential-user-scope"));
            }
        }
    }
    paths
}

impl ToolAdapter for AntigravityAdapter
{
    fn tool(&self) -> ToolId
    {
        ToolId::Antigravity
    }

    fn read_native_state(&self, target: &Target, paths: &TargetPaths, io: &dyn TargetIo) -> Result<NativeState>
    {
        let mut state = NativeState::default();
        // Prefer ~/.antigravity/settings.json (spec default) when present, falling
        // back to ~/.gemini/config/config.json if only the legacy path exists.
        let primary = &paths.antigravity_settings[0];
        let legacy = &paths.antigravity_settings[1];
        let primary_exists = io.exists(&primary.host);
        let legacy_exists = io.exists(&legacy.host);
        let selected = if primary_exists || !legacy_exists { primary } else { legacy };
        let file = read_file(io, "settings", selected)?;
        state.files.insert("settings".to_owned(), file);
        if primary_exists && legacy_exists {
            state.files.insert(
                "legacy_settings".to_owned(),
                crate::adapters::NativeFile {
                    logical_name: "legacy_settings".to_owned(),
                    path: legacy.clone(),
                    contents: None,
                },
            );
        }
        state.official_auth_present = official_auth_paths(target).iter().any(|path| io.exists(path));
        Ok(state)
    }

    fn parse_external_state(&self, _target: &Target, paths: &TargetPaths, native: &NativeState) -> Result<ExternalState>
    {
        let mut external = ExternalState::default();
        if native.file("legacy_settings").is_some() {
            external.warnings.push(format!(
                "Both {} and {} exist; managing {}.",
                paths.antigravity_settings[0].native, paths.antigravity_settings[1].native, paths.antigravity_settings[0].native
            ));
        }
        let Some(file) = native.file("settings") else {
            external.fingerprints.insert("settings".to_owned(), missing_fingerprint());
            for key in ["gateway.enabled", "gateway.url", "gateway.wireProtocol"] {
                external.managed.insert(key.to_owned(), Value::Null);
            }
            external.secret_presence.insert("gateway.apiKey".to_owned(), false);
            external.auth = Some(AuthState {
                present: native.official_auth_present,
                kind: if native.official_auth_present { AuthKind::Official } else { AuthKind::Missing },
            });
            return Ok(external);
        };
        external.fingerprints.insert("settings".to_owned(), native.fingerprint("settings"));
        external.secret_presence.insert("gateway.apiKey".to_owned(), false);

        let Some(contents) = &file.contents else {
            for (key, value) in Self::managed_values(None) {
                external.managed.insert(key, value);
            }
            external.auth = Some(AuthState {
                present: native.official_auth_present,
                kind: if native.official_auth_present { AuthKind::Official } else { AuthKind::Missing },
            });
            return Ok(external);
        };

        let root = match parse_json_object(&file.path.host, contents) {
            Ok(root) => root,
            Err(error) => {
                external.parse_errors.insert("settings".to_owned(), error.to_string());
                for (key, value) in Self::managed_values(None) {
                    external.managed.insert(key, value);
                }
                return Ok(external);
            }
        };

        let gateway = root.get("gateway").and_then(Value::as_object);
        if root.get("gateway").is_some_and(|value| !value.is_object()) {
            external.parse_errors.insert("settings".to_owned(), "gateway must be a JSON object".to_owned());
        }
        for (key, value) in Self::managed_values(gateway) {
            external.managed.insert(key, value);
        }
        let enabled = gateway.and_then(|gateway| gateway.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
        let api_key = gateway.and_then(|gateway| gateway.get("apiKey")).and_then(Value::as_str).filter(|value| !value.is_empty());
        external.secret_presence.insert("gateway.apiKey".to_owned(), api_key.is_some());
        if let Some(api_key) = api_key {
            external.secret_digests.insert("gateway.apiKey".to_owned(), fingerprint_for(api_key.as_bytes()));
        }
        let auth_kind = if enabled && api_key.is_some() {
            AuthKind::AkmuxThirdParty
        } else if native.official_auth_present {
            AuthKind::Official
        } else {
            AuthKind::Missing
        };
        external.auth = Some(AuthState {
            present: auth_kind != AuthKind::Missing,
            kind: auth_kind,
        });
        Ok(external)
    }

    fn plan(&self, context: &PlanContext<'_>, profile: &Profile) -> Result<ApplyPlan>
    {
        if context.external.has_parse_error() {
            let reason = context.external.parse_errors.values().next().cloned().unwrap_or_default();
            let path = context.native.file("settings").map(|file| file.path.host.clone()).unwrap_or_default();
            return Err(Error::CorruptNativeFile { path, reason });
        }

        let file = context.native.file("settings");
        let existing = file.and_then(|file| file.contents.as_deref());
        let mut root = match existing {
            Some(contents) => parse_json_object(&file.expect("file exists").path.host, contents)?,
            None => Map::new(),
        };
        let mut warnings: Vec<String> = context
            .target
            .detection(ToolId::Antigravity)
            .map(|detection| detection.warnings.clone())
            .unwrap_or_default();
        let mut secret_digest = None;

        match profile.mode {
            ProfileMode::Official => {
                if let Some(gateway) = root.get_mut("gateway") {
                    let Some(gateway_object) = gateway.as_object_mut() else {
                        return Err(Error::invalid("Antigravity gateway must be a JSON object"));
                    };
                    for key in ["enabled", "url", "apiKey", "wireProtocol"] {
                        gateway_object.remove(key);
                    }
                    if gateway_object.is_empty() {
                        root.remove("gateway");
                    }
                }
            }
            ProfileMode::ThirdParty => {
                if context.target.is_antigravity_gateway_unsupported() {
                    let reason = context
                        .target
                        .detection(ToolId::Antigravity)
                        .and_then(|detection| detection.reason.clone())
                        .unwrap_or_else(|| "The Windows-native agy CLI does not support enterprise gateways.".to_owned());
                    return Err(Error::Unsupported {
                        target: context.target.display_name.clone(),
                        tool: "Antigravity".to_owned(),
                        reason,
                    });
                }
                let settings = profile
                    .antigravity
                    .as_ref()
                    .ok_or_else(|| Error::invalid(format!("profile {} has no Antigravity settings", profile.id)))?;
                settings.validate()?;
                let secret = required_secret(context, &profile.id)?;
                if secret.is_empty() {
                    return Err(Error::MissingCredential(profile.id.clone()));
                }
                secret_digest = Some(fingerprint_for(secret.expose().as_bytes()));
                if root.get("gateway").is_some_and(|value| !value.is_object()) {
                    return Err(Error::invalid("Antigravity settings contains a non-object gateway; refusing to overwrite"));
                }
                let gateway = root
                    .entry("gateway".to_owned())
                    .or_insert_with(|| Value::Object(Map::new()))
                    .as_object_mut()
                    .expect("gateway object checked above");
                gateway.insert("enabled".to_owned(), Value::Bool(true));
                gateway.insert("url".to_owned(), Value::String(settings.url.clone()));
                gateway.insert("apiKey".to_owned(), Value::String(secret.expose().to_owned()));
                gateway.insert(
                    "wireProtocol".to_owned(),
                    Value::String(
                        match settings.wire_protocol {
                            WireProtocol::Genai => "genai",
                            WireProtocol::Openai => "openai",
                        }
                        .to_owned(),
                    ),
                );
            }
        }

        let gateway = root.get("gateway").and_then(Value::as_object);
        let managed = Self::managed_values(gateway);
        let secret_present = matches!(profile.mode, ProfileMode::ThirdParty);
        let mut expected = crate::adapters::ExpectedState { managed, ..Default::default() };
        expected.secret_presence.insert("gateway.apiKey".to_owned(), secret_present);
        if let Some(digest) = secret_digest {
            expected.secret_digests.insert("gateway.apiKey".to_owned(), digest);
        }

        let new_contents = serialize_json(&root)?;
        let should_skip_empty_create = existing.is_none() && root.is_empty();
        let changed = !should_skip_empty_create && existing != Some(new_contents.as_slice());
        let mut plan = ApplyPlan {
            expected,
            warnings: std::mem::take(&mut warnings),
            ..Default::default()
        };

        if let Some(input) = backup_input(context.native, "settings", Some("antigravity_settings")) {
            plan.backups.push(input);
        }

        let fingerprint = if changed {
            plan.writes.push(PlannedWrite {
                logical_name: "settings".to_owned(),
                path: file.map(|file| file.path.clone()).unwrap_or_else(|| context.paths.antigravity_default().clone()),
                contents: crate::adapters::FileContents(new_contents.clone()),
                private: true,
                classification: Some("antigravity_settings".to_owned()),
            });
            fingerprint_for(&new_contents)
        } else {
            file.map(|file| file.contents.as_deref().map(fingerprint_for).unwrap_or_else(missing_fingerprint))
                .unwrap_or_else(missing_fingerprint)
        };
        plan.expected.file_fingerprints.insert("settings".to_owned(), fingerprint);
        Ok(plan)
    }

    fn verify(&self, target: &Target, paths: &TargetPaths, native: &NativeState, expected: &crate::adapters::ExpectedState) -> Result<VerificationResult>
    {
        let external = self.parse_external_state(target, paths, native)?;
        Ok(verify_common(&external, expected))
    }
}
