use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::core::config::ConfigStore;
use crate::core::error::Result;
use crate::core::files;
use crate::core::model::{now_rfc3339, AppConfig, ToolId};
use crate::core::redaction::{mask_secret, redact_path, redact_text, redact_user_segments_in_text};

pub fn export(store: &ConfigStore, config: &AppConfig) -> Result<PathBuf>
{
    let host_home = dirs::home_dir();
    let mut targets = Vec::new();
    for target in &config.targets {
        let target_home = (!target.home.trim().is_empty()).then(|| PathBuf::from(&target.home));
        let redact_target_path = |raw: &str| {
            let p = Path::new(raw);
            let first = redact_path(p, target_home.as_deref());
            redact_path(Path::new(&first), host_home.as_deref())
        };
        let redact_target_text = |raw: &str| redact_user_segments_in_text(&redact_text(raw));

        let mut detections = Vec::new();
        for tool in ToolId::ALL {
            if let Some(detection) = target.detection(tool) {
                detections.push(json!({
                    "tool": tool.key(),
                    "installed": detection.installed,
                    "version": detection.version,
                    "executable": detection.executable.as_deref().map(redact_target_path),
                    "below_minimum": detection.below_minimum,
                    "capability": detection.capability,
                    "reason": detection.reason.as_deref().map(redact_target_text),
                    "config_paths": detection.config_paths.iter().map(|path| redact_target_path(path)).collect::<Vec<_>>(),
                    "warnings": detection.warnings.iter().map(|warning| redact_target_text(warning)).collect::<Vec<_>>(),
                    "probe_notes": detection.probe_notes.iter().map(|note| redact_target_text(note)).collect::<Vec<_>>(),
                }));
            }
        }
        let mut tools = serde_json::Map::new();
        for (tool, state) in target.tools.iter() {
            let profiles = state
                .profiles
                .iter()
                .map(|profile| {
                    json!({
                        "id": profile.id,
                        "name": redact_target_text(&profile.name),
                        "mode": profile.mode,
                        "has_credential_reference": profile.credential_ref.is_some(),
                        "antigravity": profile.antigravity.as_ref().map(|settings| json!({
                            "url": redact_target_text(&settings.url),
                            "wire_protocol": settings.wire_protocol,
                        })),
                        "codex": profile.codex.as_ref().map(|settings| json!({
                            "base_url": redact_target_text(&settings.base_url),
                            "catalog_models": settings.catalog.as_ref().map(|catalog| catalog.models.len()),
                        })),
                        "pi": profile.pi.as_ref().map(|settings| json!({
                            "provider_id": redact_target_text(&settings.provider_id),
                            "base_url": redact_target_text(&settings.base_url),
                            "api": redact_target_text(&settings.api),
                            "models": settings.models.len(),
                        })),
                    })
                })
                .collect::<Vec<_>>();
            let applied = state.applied.as_ref().map(|applied| {
                let managed: serde_json::Map<String, Value> = applied
                    .managed
                    .iter()
                    .map(|(k, v)| (redact_target_text(k), redact_json_value(v, target_home.as_deref(), host_home.as_deref())))
                    .collect();
                json!({
                    "profile_id": applied.profile_id,
                    "applied_at": applied.applied_at,
                    "managed": Value::Object(managed),
                    "secret_presence": applied.secret_presence,
                    "generated_files": applied.generated_files.iter().map(|path| redact_target_path(path)).collect::<Vec<_>>(),
                    "last_backup_id": applied.last_backup_id,
                })
            });
            tools.insert(
                tool.key().to_owned(),
                json!({
                    "active_profile_id": state.active_profile_id,
                    "profiles": profiles,
                    "applied": applied,
                }),
            );
        }
        targets.push(json!({
            "id": target.id,
            "kind": target.kind,
            "display_name": redact_target_text(&target.display_name),
            "distribution": target.distribution,
            "home": redact_target_path(&target.home),
            "os": target.os,
            "arch": target.arch,
            "status": target.status,
            "status_reason": target.status_reason.as_deref().map(redact_target_text),
            "detections": detections,
            "tools": Value::Object(tools),
        }));
    }

    let report = json!({
        "schema_version": 1,
        "generated_at": now_rfc3339(),
        "app_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "config_path": redact_path(&store.config_path(), host_home.as_deref()),
        "ui": {
            "language": config.ui.language,
            "reduce_transparency": config.ui.reduce_transparency,
            "reduce_motion": config.ui.reduce_motion,
        },
        "targets": targets,
    });

    // Defense in depth: walk the JSON value tree (instead of regexing serialized
    // JSON syntax) so string fields stay valid JSON while secrets & paths are masked.
    let redacted_report = redact_json_value(&report, host_home.as_deref(), host_home.as_deref());
    let mut bytes = serde_json::to_vec_pretty(&redacted_report).map_err(|error| crate::core::error::Error::Other(format!("could not export diagnostics: {error}")))?;
    bytes.push(b'\n');
    files::ensure_dir(&store.diagnostics_dir(), true)?;
    let file_name = format!("akmux-diagnostics-{}.json", chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ"));
    let path = store.diagnostics_dir().join(file_name);
    files::write_atomic_internal(&path, &bytes, true)?;
    Ok(path)
}

fn is_sensitive_json_key(key: &str) -> bool
{
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "apikey" | "api_key" | "api-key" | "authorization" | "auth_token" | "password" | "secret" | "access_token" | "refresh_token" | "id_token" | "credentials"
    ) || lower.ends_with("_api_key")
        || lower.ends_with("_auth_token")
        || lower.ends_with("_secret")
}

fn mask_all_leaf_values(value: &Value) -> Value
{
    match value {
        Value::String(s) if !s.is_empty() => Value::String(mask_secret(s).to_owned()),
        Value::Array(items) => Value::Array(items.iter().map(mask_all_leaf_values).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (redact_text(k), mask_all_leaf_values(v))).collect()),
        other => other.clone(),
    }
}

fn redact_json_value(value: &Value, primary_home: Option<&Path>, fallback_home: Option<&Path>) -> Value
{
    match value {
        Value::String(text) => {
            let pass1 = redact_path(Path::new(text), primary_home);
            let pass2 = redact_path(Path::new(&pass1), fallback_home);
            Value::String(redact_user_segments_in_text(&redact_text(&pass2)))
        }
        Value::Array(items) => Value::Array(items.iter().map(|item| redact_json_value(item, primary_home, fallback_home)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    let clean_key = redact_user_segments_in_text(&redact_text(k));
                    let clean_val = if is_sensitive_json_key(k) {
                        mask_all_leaf_values(v)
                    } else {
                        redact_json_value(v, primary_home, fallback_home)
                    };
                    (clean_key, clean_val)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}
