use crate::adapters::ExternalState;
use crate::core::fingerprint::{sha256_hex, MISSING};
use crate::core::model::{codex_provider_name, AppliedState, Profile, ProfileMode, SyncState, ToolId, ToolState, WireProtocol, MANAGED_CODEX_PROVIDER_ID, OFFICIAL_CODEX_BASE_URL};

pub fn evaluate_sync(tool_state: &ToolState, external: &ExternalState) -> SyncState
{
    evaluate_sync_with_desired(None, tool_state, external, None)
}

pub fn evaluate_sync_with_desired(tool: Option<ToolId>, tool_state: &ToolState, external: &ExternalState, desired_secret_digest: Option<&str>) -> SyncState
{
    if !external.parse_errors.is_empty() {
        return SyncState::Corrupt {
            details: external.parse_errors.iter().map(|(file, error)| format!("{file}: {error}")).collect::<Vec<_>>().join("; "),
        };
    }
    let Some(applied) = &tool_state.applied else {
        return SyncState::NeverApplied;
    };

    let mut managed_changed = false;
    for (key, expected) in &applied.managed {
        let actual = external.managed.get(key).cloned().unwrap_or(serde_json::Value::Null);
        if &actual != expected {
            managed_changed = true;
        }
    }
    let mut secret_changed = false;
    for (key, expected) in &applied.secret_presence {
        let actual = external.secret_presence.get(key).copied().unwrap_or(false);
        if actual != *expected {
            secret_changed = true;
        }
    }
    for (key, expected_digest) in &applied.secret_digests {
        let actual = external.secret_digests.get(key).cloned().unwrap_or_else(|| MISSING.to_owned());
        if &actual != expected_digest {
            secret_changed = true;
        }
    }

    let mut file_changed = false;
    let mut file_missing = false;
    for (logical, expected) in &applied.fingerprints {
        let actual = external.fingerprints.get(logical).cloned().unwrap_or_else(|| MISSING.to_owned());
        if &actual != expected {
            file_changed = true;
            if actual == MISSING && expected != MISSING {
                file_missing = true;
            }
        }
    }

    if file_missing {
        return SyncState::NativeMissing {
            details: "a native file written by Akmux is now missing".to_owned(),
        };
    }
    if managed_changed || secret_changed {
        return SyncState::ExternalManagedConflict {
            details: "fields managed by Akmux were changed outside the app".to_owned(),
        };
    }
    if tool_state.active_profile_id.as_deref() != Some(applied.profile_id.as_str()) {
        return SyncState::OutOfSync {
            details: "the active profile differs from the last applied profile".to_owned(),
        };
    }
    if let (Some(tool), Some(active)) = (tool, tool_state.active_profile()) {
        if let Some(reason) = desired_differs_from_applied(tool, active, applied, desired_secret_digest) {
            return SyncState::OutOfSync { details: reason };
        }
    }
    if file_changed {
        return SyncState::ExternalUnmanagedChange {
            details: "unmanaged fields changed outside the app; they will be preserved".to_owned(),
        };
    }
    SyncState::InSync
}

fn desired_differs_from_applied(tool: ToolId, profile: &Profile, applied: &AppliedState, desired_secret_digest: Option<&str>) -> Option<String>
{
    let drift = || Some("the active profile settings or key changed since the last apply".to_owned());
    let managed_value = |key: &str| applied.managed.get(key).cloned().unwrap_or(serde_json::Value::Null);
    let secret_matches = |key: &str, expect_present: bool| -> bool {
        if applied.secret_presence.get(key).copied().unwrap_or(false) != expect_present {
            return false;
        }
        if expect_present {
            if let Some(desired) = desired_secret_digest {
                return applied.secret_digests.get(key).map(String::as_str) == Some(desired);
            }
        }
        true
    };

    match (tool, profile.mode) {
        (ToolId::Antigravity, ProfileMode::Official) => {
            if managed_value("gateway.enabled") != serde_json::Value::Null
                || managed_value("gateway.url") != serde_json::Value::Null
                || managed_value("gateway.wireProtocol") != serde_json::Value::Null
                || !secret_matches("gateway.apiKey", false)
            {
                return drift();
            }
        }
        (ToolId::Antigravity, ProfileMode::ThirdParty) => {
            let Some(settings) = profile.antigravity.as_ref() else {
                return drift();
            };
            let wire = match settings.wire_protocol {
                WireProtocol::Genai => "genai",
                WireProtocol::Openai => "openai",
            };
            if managed_value("gateway.enabled") != serde_json::Value::Bool(true)
                || managed_value("gateway.url") != serde_json::Value::String(settings.url.clone())
                || managed_value("gateway.wireProtocol") != serde_json::Value::String(wire.to_owned())
                || !secret_matches("gateway.apiKey", true)
            {
                return drift();
            }
        }
        (ToolId::Codex, ProfileMode::Official) => {
            let catalog_fp = applied.fingerprints.get("catalog").map(String::as_str);
            if managed_value("model_provider") != serde_json::Value::String(MANAGED_CODEX_PROVIDER_ID.to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.name")) != serde_json::Value::String("OpenAI".to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.base_url")) != serde_json::Value::String(OFFICIAL_CODEX_BASE_URL.to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.wire_api")) != serde_json::Value::String("responses".to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.requires_openai_auth")) != serde_json::Value::Bool(true)
                || applied.managed.get("model_catalog_json").is_some_and(|v| !v.is_null())
                || catalog_fp.is_some_and(|fp| fp != MISSING)
                || !secret_matches("auth.OPENAI_API_KEY", false)
            {
                return drift();
            }
        }
        (ToolId::Codex, ProfileMode::ThirdParty) => {
            let Some(settings) = profile.codex.as_ref() else {
                return drift();
            };
            if managed_value("model_provider") != serde_json::Value::String(MANAGED_CODEX_PROVIDER_ID.to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.name")) != serde_json::Value::String(codex_provider_name(profile))
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.base_url")) != serde_json::Value::String(settings.base_url.clone())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.wire_api")) != serde_json::Value::String("responses".to_owned())
                || managed_value(&format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.requires_openai_auth")) != serde_json::Value::Bool(true)
                || !secret_matches("auth.OPENAI_API_KEY", true)
            {
                return drift();
            }
            match &settings.catalog {
                Some(catalog) => {
                    let Some(default) = catalog.default_model() else {
                        return drift();
                    };
                    if managed_value("model_catalog_json") == serde_json::Value::Null
                        || managed_value("model") != serde_json::Value::String(default.slug.clone())
                        || managed_value("model_reasoning_effort") != serde_json::Value::String(default.default_reasoning_effort.clone())
                    {
                        return drift();
                    }
                    let Ok(catalog_json) = catalog.to_codex_json() else {
                        return drift();
                    };
                    let Ok(mut bytes) = serde_json::to_vec_pretty(&catalog_json) else {
                        return drift();
                    };
                    bytes.push(b'\n');
                    let desired_fp = sha256_hex(&bytes);
                    if applied.fingerprints.get("catalog").map(String::as_str) != Some(desired_fp.as_str()) {
                        return drift();
                    }
                }
                None => {
                    let catalog_fp = applied.fingerprints.get("catalog").map(String::as_str);
                    if applied.managed.get("model_catalog_json").is_some_and(|v| !v.is_null()) || catalog_fp.is_some_and(|fp| fp != MISSING) {
                        return drift();
                    }
                }
            }
        }
        (ToolId::Pi, ProfileMode::Official) => {
            if managed_value("settings.defaultProvider") != serde_json::Value::Null
                || managed_value("providers.baseUrl") != serde_json::Value::Null
                || !secret_matches("auth.apiKey", false)
            {
                return drift();
            }
        }
        (ToolId::Pi, ProfileMode::ThirdParty) => {
            let Some(settings) = profile.pi.as_ref() else {
                return drift();
            };
            let expected_models = serde_json::Value::Array(
                settings
                    .models
                    .iter()
                    .map(|m| {
                        let mut obj = serde_json::Map::new();
                        obj.insert("id".into(), serde_json::Value::String(m.id.clone()));
                        if let Some(name) = &m.name {
                            obj.insert("name".into(), serde_json::Value::String(name.clone()));
                        }
                        if let Some(api) = &m.api {
                            obj.insert("api".into(), serde_json::Value::String(api.clone()));
                        }
                        obj.insert("reasoning".into(), serde_json::Value::Bool(m.reasoning));
                        if let Some(cw) = m.context_window {
                            obj.insert("contextWindow".into(), serde_json::Value::Number(cw.into()));
                        }
                        if let Some(mt) = m.max_tokens {
                            obj.insert("maxTokens".into(), serde_json::Value::Number(mt.into()));
                        }
                        serde_json::Value::Object(obj)
                    })
                    .collect(),
            );
            if managed_value("settings.defaultProvider") != serde_json::Value::String(settings.provider_id.clone())
                || managed_value("providers.baseUrl") != serde_json::Value::String(settings.base_url.clone())
                || managed_value("providers.api") != serde_json::Value::String(settings.api.clone())
                || managed_value("providers.models") != expected_models
                || !secret_matches("auth.apiKey", true)
            {
                return drift();
            }
        }
    }
    None
}
