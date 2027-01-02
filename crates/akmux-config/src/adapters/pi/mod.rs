#[cfg(test)]
mod tests;

use serde_json::{json, Map, Value};

use crate::adapters::{
    backup_input, fingerprint_for, missing_fingerprint, parse_json_object, read_file, required_secret, serialize_json, verify_common, ApplyPlan, AuthKind, AuthState,
    ExternalState, FileContents, NativeState, PlanContext, PlannedWrite, ToolAdapter, VerificationResult,
};
use crate::core::error::{Error, Result};
use crate::core::model::{Profile, ProfileMode, Target, ToolId};
use crate::targets::io::TargetIo;
use crate::targets::paths::TargetPaths;

pub const MANAGED_PI_PROVIDER_ID: &str = "akmux";

pub static PI_ADAPTER: PiAdapter = PiAdapter;

pub struct PiAdapter;

impl PiAdapter
{
    fn managed_provider_id(profile: &Profile) -> String
    {
        profile
            .pi
            .as_ref()
            .map(|p| p.provider_id.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(MANAGED_PI_PROVIDER_ID)
            .to_owned()
    }
}

impl ToolAdapter for PiAdapter
{
    fn tool(&self) -> ToolId
    {
        ToolId::Pi
    }

    fn read_native_state(&self, _target: &Target, paths: &TargetPaths, io: &dyn TargetIo) -> Result<NativeState>
    {
        let mut state = NativeState::default();
        let models = read_file(io, "models", &paths.pi_models)?;
        let auth = read_file(io, "auth", &paths.pi_auth)?;
        let settings = read_file(io, "settings", &paths.pi_settings)?;
        let custom_provider_ids: std::collections::HashSet<String> = models
            .contents
            .as_deref()
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .and_then(|v| v.get("providers").and_then(Value::as_object).cloned())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        state.official_auth_present = auth
            .contents
            .as_deref()
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .and_then(|v| v.as_object().cloned())
            .is_some_and(|obj| obj.keys().any(|k| k != MANAGED_PI_PROVIDER_ID && !custom_provider_ids.contains(k)));
        state.files.insert("models".to_owned(), models);
        state.files.insert("auth".to_owned(), auth);
        state.files.insert("settings".to_owned(), settings);
        Ok(state)
    }

    fn parse_external_state(&self, _target: &Target, _paths: &TargetPaths, native: &NativeState) -> Result<ExternalState>
    {
        let mut external = ExternalState::default();
        for key in ["models", "auth", "settings"] {
            external.fingerprints.insert(key.to_owned(), native.fingerprint(key));
        }

        let models_root = match native.file("models").and_then(|f| f.contents.as_deref().map(|c| (&f.path.host, c))) {
            Some((path, contents)) => match parse_json_object(path, contents) {
                Ok(obj) => Some(obj),
                Err(err) => {
                    external.parse_errors.insert("models".to_owned(), err.to_string());
                    None
                }
            },
            None => None,
        };

        let auth_root = match native.file("auth").and_then(|f| f.contents.as_deref().map(|c| (&f.path.host, c))) {
            Some((path, contents)) => match parse_json_object(path, contents) {
                Ok(obj) => Some(obj),
                Err(err) => {
                    external.parse_errors.insert("auth".to_owned(), err.to_string());
                    None
                }
            },
            None => None,
        };

        let settings_root = match native.file("settings").and_then(|f| f.contents.as_deref().map(|c| (&f.path.host, c))) {
            Some((path, contents)) => match parse_json_object(path, contents) {
                Ok(obj) => Some(obj),
                Err(err) => {
                    external.parse_errors.insert("settings".to_owned(), err.to_string());
                    None
                }
            },
            None => None,
        };

        let models_providers = models_root.as_ref().and_then(|m| m.get("providers")).and_then(Value::as_object);
        let default_provider = settings_root.as_ref().and_then(|s| s.get("defaultProvider")).and_then(Value::as_str);

        // Only treat `defaultProvider` as AkironMux-managed when it is actually defined in `models.json["providers"]`
        // (or equals `"akmux"`). Official built-in providers like `"anthropic"` live solely in `auth.json` and must NEVER
        // collide with AkironMux ThirdParty/Official verification (`H6`).
        let managed_pid: Option<&str> = default_provider
            .filter(|pid| models_providers.is_some_and(|map| map.contains_key(*pid)))
            .or_else(|| models_providers.and_then(|map| map.contains_key(MANAGED_PI_PROVIDER_ID).then_some(MANAGED_PI_PROVIDER_ID)));

        let managed_provider_obj = managed_pid.and_then(|pid| models_providers.and_then(|p| p.get(pid)).and_then(Value::as_object));

        external.managed.insert(
            "settings.defaultProvider".to_owned(),
            managed_pid.map(|s| Value::String(s.to_owned())).unwrap_or(Value::Null),
        );
        external.managed.insert(
            "providers.baseUrl".to_owned(),
            managed_provider_obj.and_then(|p| p.get("baseUrl")).cloned().unwrap_or(Value::Null),
        );
        external
            .managed
            .insert("providers.api".to_owned(), managed_provider_obj.and_then(|p| p.get("api")).cloned().unwrap_or(Value::Null));
        external.managed.insert(
            "providers.models".to_owned(),
            managed_provider_obj.and_then(|p| p.get("models")).cloned().unwrap_or_else(|| Value::Array(Vec::new())),
        );

        let key_value = managed_pid
            .and_then(|pid| auth_root.as_ref().and_then(|a| a.get(pid)))
            .and_then(|v| v.get("key").and_then(Value::as_str).or_else(|| v.as_str()))
            .filter(|s| !s.is_empty());

        external.secret_presence.insert("auth.apiKey".to_owned(), key_value.is_some());
        if let Some(k) = key_value {
            external.secret_digests.insert("auth.apiKey".to_owned(), fingerprint_for(k.as_bytes()));
        }

        let auth_kind = if managed_provider_obj.is_some() && key_value.is_some() {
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
            let (file, reason) = context
                .external
                .parse_errors
                .iter()
                .next()
                .map(|(f, r)| (f.clone(), r.clone()))
                .unwrap_or_else(|| ("models".to_owned(), "parse error".to_owned()));
            let path = context.native.file(&file).map(|f| f.path.host.clone()).unwrap_or_default();
            return Err(Error::CorruptNativeFile { path, reason });
        }

        let models_existing = context.native.contents("models");
        let auth_existing = context.native.contents("auth");
        let settings_existing = context.native.contents("settings");

        let mut models_root = match models_existing {
            Some(c) => parse_json_object(&context.paths.pi_models.host, c)?,
            None => Map::new(),
        };
        let mut auth_root = match auth_existing {
            Some(c) => parse_json_object(&context.paths.pi_auth.host, c)?,
            None => Map::new(),
        };
        let mut settings_root = match settings_existing {
            Some(c) => parse_json_object(&context.paths.pi_settings.host, c)?,
            None => Map::new(),
        };

        let mut expected = crate::adapters::ExpectedState::default();
        let mut plan = ApplyPlan::default();

        let previously_managed_pid = context
            .tool_state
            .applied
            .as_ref()
            .and_then(|a| a.managed.get("settings.defaultProvider"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        match profile.mode {
            ProfileMode::Official => {
                let mut remove_ids = vec![MANAGED_PI_PROVIDER_ID.to_owned()];
                if let Some(prev) = previously_managed_pid.as_deref() {
                    if !remove_ids.iter().any(|x| x == prev) {
                        remove_ids.push(prev.to_owned());
                    }
                }
                for rid in &remove_ids {
                    if let Some(providers) = models_root.get_mut("providers").and_then(Value::as_object_mut) {
                        providers.remove(rid);
                    }
                    auth_root.remove(rid);
                    if settings_root.get("defaultProvider").and_then(Value::as_str) == Some(rid.as_str()) {
                        settings_root.remove("defaultProvider");
                        settings_root.remove("defaultModel");
                    }
                }
                expected.managed.insert("settings.defaultProvider".to_owned(), Value::Null);
                expected.managed.insert("providers.baseUrl".to_owned(), Value::Null);
                expected.managed.insert("providers.api".to_owned(), Value::Null);
                expected.managed.insert("providers.models".to_owned(), Value::Array(Vec::new()));
                expected.secret_presence.insert("auth.apiKey".to_owned(), false);
            }
            ProfileMode::ThirdParty => {
                let pi_cfg = profile.pi.as_ref().ok_or_else(|| Error::invalid(format!("profile {} has no Pi settings", profile.id)))?;
                pi_cfg.validate()?;
                let secret = required_secret(context, &profile.id)?;
                if secret.is_empty() {
                    return Err(Error::MissingCredential(profile.id.clone()));
                }
                let provider_id = Self::managed_provider_id(profile);

                // Clean up previous managed provider_id if user renamed provider_id
                if let Some(prev) = previously_managed_pid.as_deref() {
                    if prev != provider_id {
                        if let Some(providers) = models_root.get_mut("providers").and_then(Value::as_object_mut) {
                            providers.remove(prev);
                        }
                        auth_root.remove(prev);
                    }
                }

                let providers = models_root
                    .entry("providers".to_owned())
                    .or_insert_with(|| Value::Object(Map::new()))
                    .as_object_mut()
                    .ok_or_else(|| Error::invalid("Pi models.json providers must be a JSON object"))?;

                let models_arr: Vec<Value> = pi_cfg
                    .models
                    .iter()
                    .map(|m| {
                        let mut obj = Map::new();
                        obj.insert("id".into(), Value::String(m.id.clone()));
                        if let Some(name) = &m.name {
                            obj.insert("name".into(), Value::String(name.clone()));
                        }
                        if let Some(api) = &m.api {
                            obj.insert("api".into(), Value::String(api.clone()));
                        }
                        obj.insert("reasoning".into(), Value::Bool(m.reasoning));
                        if let Some(cw) = m.context_window {
                            obj.insert("contextWindow".into(), Value::Number(cw.into()));
                        }
                        if let Some(mt) = m.max_tokens {
                            obj.insert("maxTokens".into(), Value::Number(mt.into()));
                        }
                        Value::Object(obj)
                    })
                    .collect();

                let mut provider_entry = Map::new();
                provider_entry.insert("name".into(), Value::String(profile.name.clone()));
                provider_entry.insert("baseUrl".into(), Value::String(pi_cfg.base_url.clone()));
                provider_entry.insert("api".into(), Value::String(pi_cfg.api.clone()));
                provider_entry.insert("authHeader".into(), Value::Bool(true));
                if !models_arr.is_empty() {
                    provider_entry.insert("models".into(), Value::Array(models_arr.clone()));
                }
                providers.insert(provider_id.clone(), Value::Object(provider_entry));

                auth_root.insert(
                    provider_id.clone(),
                    json!({
                        "type": "api_key",
                        "key": secret.expose(),
                    }),
                );

                settings_root.insert("defaultProvider".into(), Value::String(provider_id.clone()));
                if let Some(first_model) = pi_cfg.models.first() {
                    settings_root.insert("defaultModel".into(), Value::String(first_model.id.clone()));
                }

                expected.managed.insert("settings.defaultProvider".into(), Value::String(provider_id));
                expected.managed.insert("providers.baseUrl".into(), Value::String(pi_cfg.base_url.clone()));
                expected.managed.insert("providers.api".into(), Value::String(pi_cfg.api.clone()));
                expected.managed.insert("providers.models".into(), Value::Array(models_arr));
                expected.secret_presence.insert("auth.apiKey".into(), true);
                expected.secret_digests.insert("auth.apiKey".into(), fingerprint_for(secret.expose().as_bytes()));
            }
        }

        if let Some(b) = backup_input(context.native, "models", Some("pi_models")) {
            plan.backups.push(b);
        }
        if let Some(b) = backup_input(context.native, "auth", Some("third_party_auth")) {
            plan.backups.push(b);
        }
        if let Some(b) = backup_input(context.native, "settings", Some("pi_settings")) {
            plan.backups.push(b);
        }

        let models_bytes = serialize_json(&models_root)?;
        let auth_bytes = serialize_json(&auth_root)?;
        let settings_bytes = serialize_json(&settings_root)?;

        for (logical, existing, next_bytes, path, private, classification) in [
            ("models", models_existing, models_bytes, &context.paths.pi_models, false, "pi_models"),
            ("auth", auth_existing, auth_bytes, &context.paths.pi_auth, true, "third_party_auth"),
            ("settings", settings_existing, settings_bytes, &context.paths.pi_settings, false, "pi_settings"),
        ] {
            let skip_empty = existing.is_none() && next_bytes.as_slice() == b"{}\n";
            if !skip_empty && existing != Some(next_bytes.as_slice()) {
                plan.writes.push(PlannedWrite {
                    logical_name: logical.to_owned(),
                    path: path.clone(),
                    contents: FileContents(next_bytes.clone()),
                    private,
                    classification: Some(classification.to_owned()),
                });
                expected.file_fingerprints.insert(logical.to_owned(), fingerprint_for(&next_bytes));
            } else {
                expected
                    .file_fingerprints
                    .insert(logical.to_owned(), existing.map(fingerprint_for).unwrap_or_else(missing_fingerprint));
            }
        }

        plan.expected = expected;
        Ok(plan)
    }

    fn verify(&self, target: &Target, paths: &TargetPaths, native: &NativeState, expected: &crate::adapters::ExpectedState) -> Result<VerificationResult>
    {
        let external = self.parse_external_state(target, paths, native)?;
        Ok(verify_common(&external, expected))
    }
}
