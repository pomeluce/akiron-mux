use serde_json::{Map, Value};

use crate::adapters::{
    backup_input, fingerprint_for, missing_fingerprint, parse_json_object, read_file, required_secret, serialize_json, verify_common, ApplyPlan, AuthKind, AuthState,
    ExpectedState, ExternalState, NativeState, PlanContext, PlannedWrite, ToolAdapter, VerificationResult,
};
use crate::core::error::{Error, Result};
use crate::core::model::{Profile, ProfileMode, Target, ToolId, CLAUDE_MODEL_ENV_KEYS};
use crate::targets::io::TargetIo;
use crate::targets::paths::{host_path_for_native, join_native, TargetPaths};

pub static CLAUDE_ADAPTER: ClaudeAdapter = ClaudeAdapter;

const MANAGED_KEYS: [&str; 2] = ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN"];

pub struct ClaudeAdapter;

impl ClaudeAdapter
{
    fn managed_values(env: Option<&Map<String, Value>>) -> std::collections::BTreeMap<String, Value>
    {
        let mut managed = std::collections::BTreeMap::new();
        for key in MANAGED_KEYS.into_iter().chain(CLAUDE_MODEL_ENV_KEYS) {
            if key == "ANTHROPIC_AUTH_TOKEN" {
                continue;
            }
            managed.insert(format!("env.{key}"), env.and_then(|env| env.get(key)).cloned().unwrap_or(Value::Null));
        }
        managed
    }
}

impl ToolAdapter for ClaudeAdapter
{
    fn tool(&self) -> ToolId
    {
        ToolId::ClaudeCode
    }

    fn read_native_state(&self, target: &Target, paths: &TargetPaths, io: &dyn TargetIo) -> Result<NativeState>
    {
        let mut state = NativeState::default();
        let file = read_file(io, "settings", &paths.claude_settings)?;
        state.files.insert("settings".to_owned(), file);
        let home = target.home.trim_end_matches(['/', '\\']);
        if !home.is_empty() {
            let creds_path = host_path_for_native(target, &join_native(home, ".claude/.credentials.json"));
            let has_creds = io.exists(&creds_path);
            let has_oauth_account = if has_creds {
                true
            } else {
                let claude_json_path = host_path_for_native(target, &join_native(home, ".claude.json"));
                io.read(&claude_json_path)
                    .ok()
                    .flatten()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                    .and_then(|value| value.get("oauthAccount").cloned())
                    .is_some_and(|account| !account.is_null())
            };
            state.official_auth_present = has_oauth_account;
        }
        Ok(state)
    }

    fn parse_external_state(&self, _target: &Target, _paths: &TargetPaths, native: &NativeState) -> Result<ExternalState>
    {
        let mut external = ExternalState::default();
        external.fingerprints.insert("settings".to_owned(), native.fingerprint("settings"));
        external.secret_presence.insert("env.ANTHROPIC_AUTH_TOKEN".to_owned(), false);

        let Some(file) = native.file("settings") else {
            for (key, value) in Self::managed_values(None) {
                external.managed.insert(key, value);
            }
            external.auth = Some(AuthState {
                present: native.official_auth_present,
                kind: if native.official_auth_present { AuthKind::Official } else { AuthKind::Missing },
            });
            return Ok(external);
        };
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
        let env = root.get("env").and_then(Value::as_object);
        if root.get("env").is_some_and(|value| !value.is_object()) {
            external.parse_errors.insert("settings".to_owned(), "env must be a JSON object".to_owned());
        }
        for (key, value) in Self::managed_values(env) {
            external.managed.insert(key, value);
        }
        let token = env
            .and_then(|env| env.get("ANTHROPIC_AUTH_TOKEN").or_else(|| env.get("ANTHROPIC_API_KEY")))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        external.secret_presence.insert("env.ANTHROPIC_AUTH_TOKEN".to_owned(), token.is_some());
        if let Some(token) = token {
            external.secret_digests.insert("env.ANTHROPIC_AUTH_TOKEN".to_owned(), fingerprint_for(token.as_bytes()));
        }
        let auth_kind = if token.is_some() {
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
        if root.get("env").is_some_and(|value| !value.is_object()) {
            return Err(Error::invalid("Claude settings env must be a JSON object; refusing to overwrite"));
        }
        let mut secret_digest = None;

        match profile.mode {
            ProfileMode::Official => {
                if let Some(env) = root.get_mut("env").and_then(Value::as_object_mut) {
                    env.remove("ANTHROPIC_BASE_URL");
                    env.remove("ANTHROPIC_AUTH_TOKEN");
                    env.remove("ANTHROPIC_API_KEY");
                    for key in CLAUDE_MODEL_ENV_KEYS {
                        env.remove(key);
                    }
                    if env.is_empty() {
                        root.remove("env");
                    }
                }
            }
            ProfileMode::ThirdParty => {
                let settings = profile
                    .claude
                    .as_ref()
                    .ok_or_else(|| Error::invalid(format!("profile {} has no Claude settings", profile.id)))?;
                settings.validate()?;
                let secret = required_secret(context, &profile.id)?;
                if secret.is_empty() {
                    return Err(Error::MissingCredential(profile.id.clone()));
                }
                if root.get("env").is_none() {
                    root.insert("env".to_owned(), Value::Object(Map::new()));
                }
                let env = root.get_mut("env").and_then(Value::as_object_mut).expect("env object ensured above");
                secret_digest = Some(fingerprint_for(secret.expose().as_bytes()));
                env.remove("ANTHROPIC_API_KEY");
                env.insert("ANTHROPIC_BASE_URL".to_owned(), Value::String(settings.base_url.clone()));
                env.insert("ANTHROPIC_AUTH_TOKEN".to_owned(), Value::String(secret.expose().to_owned()));
                for (key, value) in settings.model_entries() {
                    match value.map(str::trim).filter(|value| !value.is_empty()) {
                        Some(value) => {
                            env.insert(key.to_owned(), Value::String(value.to_owned()));
                        }
                        None => {
                            env.remove(key);
                        }
                    }
                }
            }
        }

        let env_map = root.get("env").and_then(Value::as_object);
        let managed = Self::managed_values(env_map);
        let mut expected = ExpectedState { managed, ..Default::default() };
        let secret_present = profile.mode == ProfileMode::ThirdParty;
        expected.secret_presence.insert("env.ANTHROPIC_AUTH_TOKEN".to_owned(), secret_present);
        if let Some(digest) = secret_digest {
            expected.secret_digests.insert("env.ANTHROPIC_AUTH_TOKEN".to_owned(), digest);
        }

        let new_contents = serialize_json(&root)?;
        let should_skip_empty_create = existing.is_none() && root.is_empty();
        let changed = !should_skip_empty_create && existing != Some(new_contents.as_slice());
        let mut plan = ApplyPlan { expected, ..Default::default() };
        if let Some(input) = backup_input(context.native, "settings", Some("claude_settings")) {
            plan.backups.push(input);
        }
        let fingerprint = if changed {
            plan.writes.push(PlannedWrite {
                logical_name: "settings".to_owned(),
                path: file.map(|file| file.path.clone()).unwrap_or_else(|| context.paths.claude_settings.clone()),
                contents: crate::adapters::FileContents(new_contents.clone()),
                private: true,
                classification: Some("claude_settings".to_owned()),
            });
            fingerprint_for(&new_contents)
        } else {
            file.map(|file| file.contents.as_deref().map(fingerprint_for).unwrap_or_else(missing_fingerprint))
                .unwrap_or_else(missing_fingerprint)
        };
        plan.expected.file_fingerprints.insert("settings".to_owned(), fingerprint);
        Ok(plan)
    }

    fn verify(&self, target: &Target, paths: &TargetPaths, native: &NativeState, expected: &ExpectedState) -> Result<VerificationResult>
    {
        let external = self.parse_external_state(target, paths, native)?;
        Ok(verify_common(&external, expected))
    }
}
