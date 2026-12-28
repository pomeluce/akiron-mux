//! Antigravity global `<AGY_HOME>/settings.json` persistence and native model discovery.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use akmux_protocol::*;
use serde_json::Value;

use super::antigravity_match::{match_agy_model_ref, resolve_agy_model_id_and_label};
use super::antigravity_parse::{fallback_antigravity_models, peek_agy_cli_models_cached, query_agy_cli_models_cached, trigger_agy_cli_models_refresh_bg};

fn agy_home_dir(home_dir: &Path) -> PathBuf
{
    std::env::var_os("AGY_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir.join(".gemini/antigravity-cli"))
}

/// Explicitly warms the Antigravity CLI model cache on a background worker at daemon startup (`#7`).
pub fn warm_agy_models_cache(home_dir: &Path)
{
    let agy_home = agy_home_dir(home_dir);
    let _ = query_agy_cli_models_cached(&agy_home);
}

/// Reads the active global Antigravity model + Orchestrator Planner/Executor configuration
/// from `<AGY_HOME>/settings.json` WITHOUT blocking on `agy models` (`#2`, `#7`, `#8`).
pub fn read_agy_global_model_config(home_dir: &Path) -> AntigravityGlobalModelConfig
{
    let agy_home = agy_home_dir(home_dir);
    let (mut models, needs_refresh) = peek_agy_cli_models_cached(&agy_home);
    if needs_refresh {
        trigger_agy_cli_models_refresh_bg(agy_home.clone());
    }
    if models.is_empty() {
        models = fallback_antigravity_models();
    }
    read_agy_global_model_config_with_models(&agy_home, &models)
}

pub(super) fn read_agy_global_model_config_with_models(agy_home: &Path, models: &[AgentModelInfo]) -> AntigravityGlobalModelConfig
{
    let raw_val = fs::read_to_string(agy_home.join("settings.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());

    let raw_model = raw_val.as_ref().and_then(|v| {
        v.get("model")
            .and_then(|m| {
                m.as_str()
                    .or_else(|| m.get("name").and_then(Value::as_str))
                    .or_else(|| m.get("default").and_then(Value::as_str))
            })
            .map(ToOwned::to_owned)
    });

    let raw_planner = raw_val
        .as_ref()
        .and_then(|v| v.pointer("/orchestrator/planner").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let raw_executor = raw_val
        .as_ref()
        .and_then(|v| v.pointer("/orchestrator/executor").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let default_non_orch = models.iter().find(|m| !m.is_orchestrator);
    let fallback_planner = default_non_orch
        .map(|m| resolve_agy_model_id_and_label(models, &m.id, m.default_thinking.as_deref()).0)
        .unwrap_or_else(|| "gemini-4-neon-high".into());
    let fallback_executor = models
        .iter()
        .find(|m| !m.is_orchestrator && (m.id.contains("hydrogen") || m.id.contains("carbon")))
        .or(default_non_orch)
        .map(|m| resolve_agy_model_id_and_label(models, &m.id, m.default_thinking.as_deref()).0)
        .unwrap_or_else(|| fallback_planner.clone());

    let planner_native = raw_planner
        .as_deref()
        .map(|p| resolve_agy_model_id_and_label(models, p, None).0)
        .unwrap_or(fallback_planner);
    let executor_native = raw_executor
        .as_deref()
        .map(|e| resolve_agy_model_id_and_label(models, e, None).0)
        .unwrap_or(fallback_executor);

    let (model, reasoning_effort, native_model) = if let Some(raw) = raw_model.as_deref() {
        let (base_id, tier) = match_agy_model_ref(raw, models);
        let (native, _) = resolve_agy_model_id_and_label(models, &base_id, tier.as_deref());
        (Some(base_id), tier, Some(native))
    } else if let Some(def) = default_non_orch {
        let (native, _) = resolve_agy_model_id_and_label(models, &def.id, def.default_thinking.as_deref());
        (Some(def.id.clone()), def.default_thinking.clone(), Some(native))
    } else {
        (None, None, None)
    };

    AntigravityGlobalModelConfig {
        model,
        reasoning_effort,
        native_model,
        orchestrator: Some(AntigravityOrchestratorConfig {
            planner: planner_native,
            executor: executor_native,
        }),
    }
}

/// Process-wide write serializer for atomic `<AGY_HOME>/settings.json` updates (`P0-1`).
static AGY_SETTINGS_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Updates the `"model"` field in `settings.json`, preserving sibling keys if `"model"`
/// was previously stored as a JSON object (`{"name": ..., ...}`).
fn set_agy_settings_model_value(obj: &mut serde_json::Map<String, Value>, model_label: String)
{
    if let Some(existing_obj) = obj.get_mut("model").and_then(Value::as_object_mut) {
        if existing_obj.contains_key("name") || !existing_obj.contains_key("default") {
            existing_obj.insert("name".into(), Value::String(model_label));
        } else {
            existing_obj.insert("default".into(), Value::String(model_label));
        }
    } else {
        obj.insert("model".into(), Value::String(model_label));
    }
}

/// Atomically updates `<AGY_HOME>/settings.json` with the selected global Antigravity model
/// and/or Orchestrator Planner/Executor models while preserving all unrelated keys (`#2`, `#8`).
pub fn write_agy_global_model_config(
    home_dir: &Path,
    model_id: &str,
    reasoning_effort: Option<&str>,
    orchestrator_planner: Option<&str>,
    orchestrator_executor: Option<&str>,
) -> Result<AntigravityGlobalModelConfig, RpcError>
{
    let _write_guard = AGY_SETTINGS_WRITE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| RpcError::new(RpcErrorCode::Internal, "AGY settings lock poisoned"))?;

    let agy_home = agy_home_dir(home_dir);
    let (mut models, needs_refresh) = peek_agy_cli_models_cached(&agy_home);
    if needs_refresh {
        trigger_agy_cli_models_refresh_bg(agy_home.clone());
    }
    if models.is_empty() {
        models = fallback_antigravity_models();
    }

    let settings_path = agy_home.join("settings.json");
    let mut doc: Value = if settings_path.exists() {
        let raw = fs::read_to_string(&settings_path)
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to read existing AGY settings.json (refusing to overwrite): {e}")))?;
        let parsed: Value = serde_json::from_str(&raw).map_err(|e| {
            RpcError::new(
                RpcErrorCode::InvalidRequest,
                format!("existing AGY settings.json is not valid JSON (refusing to overwrite): {e}"),
            )
        })?;
        if !parsed.is_object() {
            return Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                "existing AGY settings.json root is not a JSON object (refusing to overwrite)",
            ));
        }
        parsed
    } else {
        serde_json::json!({})
    };

    let (base_id, _) = match_agy_model_ref(model_id, &models);
    if let Some(obj) = doc.as_object_mut() {
        if base_id == "orchestrator" {
            let current = read_agy_global_model_config_with_models(&agy_home, &models);
            let cur_orch = current.orchestrator.unwrap_or_default();
            let p_raw = orchestrator_planner.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&cur_orch.planner);
            let e_raw = orchestrator_executor.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&cur_orch.executor);
            let (_, planner_label) = resolve_agy_model_id_and_label(&models, p_raw, None);
            let (_, executor_label) = resolve_agy_model_id_and_label(&models, e_raw, None);
            let orch_label = if planner_label.to_ascii_lowercase().contains("carbon") {
                "Orchestrator (Carbon)"
            } else {
                "Orchestrator (Neon)"
            };
            set_agy_settings_model_value(obj, orch_label.into());
            let orch_entry = obj.entry("orchestrator").or_insert_with(|| serde_json::json!({}));
            if !orch_entry.is_object() {
                *orch_entry = serde_json::json!({});
            }
            if let Some(o) = orch_entry.as_object_mut() {
                o.insert("planner".into(), Value::String(planner_label));
                o.insert("executor".into(), Value::String(executor_label));
            }
        } else {
            let (_, model_label) = resolve_agy_model_id_and_label(&models, model_id, reasoning_effort);
            set_agy_settings_model_value(obj, model_label);
            if orchestrator_planner.is_some() || orchestrator_executor.is_some() {
                let orch_entry = obj.entry("orchestrator").or_insert_with(|| serde_json::json!({}));
                if !orch_entry.is_object() {
                    *orch_entry = serde_json::json!({});
                }
                if let Some(o) = orch_entry.as_object_mut() {
                    if let Some(p) = orchestrator_planner.map(str::trim).filter(|s| !s.is_empty()) {
                        let (_, lbl) = resolve_agy_model_id_and_label(&models, p, None);
                        o.insert("planner".into(), Value::String(lbl));
                    }
                    if let Some(e) = orchestrator_executor.map(str::trim).filter(|s| !s.is_empty()) {
                        let (_, lbl) = resolve_agy_model_id_and_label(&models, e, None);
                        o.insert("executor".into(), Value::String(lbl));
                    }
                }
            }
        }
    }

    if let Some(parent) = settings_path.parent() {
        #[cfg(unix)]
        let newly_created = !parent.exists();
        fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to create AGY_HOME: {e}")))?;
        #[cfg(unix)]
        if newly_created {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let formatted = serde_json::to_string_pretty(&doc).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let tmp_path = agy_home.join(format!(".settings.json.akmux-{}.tmp", uuid::Uuid::new_v4()));
    {
        use std::io::Write;
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mode = fs::metadata(&settings_path).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o600);
            opts.mode(mode);
        }
        let mut tmp_file = opts
            .open(&tmp_path)
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed creating AGY settings temp file: {e}")))?;
        if let Err(err) = tmp_file.write_all(format!("{formatted}\n").as_bytes()).and_then(|_| tmp_file.sync_all()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(RpcError::new(RpcErrorCode::Internal, format!("failed writing AGY settings temp file: {err}")));
        }
    }
    if let Err(err) = fs::rename(&tmp_path, &settings_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(RpcError::new(RpcErrorCode::Internal, format!("failed replacing AGY settings.json: {err}")));
    }

    Ok(read_agy_global_model_config_with_models(&agy_home, &models))
}

/// Resolves a grouped Antigravity `(base_model, thinking_tier)` selection back to the
/// exact native `agy --model <id>` identifier (e.g. `gemini-4-neon` + `xhigh` -> `gemini-4-neon-xhigh`,
/// or `orchestrator` -> `gemini-pro-orchestrator-carbon` / `gemini-pro-orchestrator-neon` matching `settings.json`).
pub fn resolve_agy_native_model_id(home_dir: &Path, model_id: Option<&str>, thinking: Option<&str>) -> Option<String>
{
    let raw_model = model_id.map(str::trim).filter(|s| !s.is_empty())?;
    let agy_home = agy_home_dir(home_dir);
    let models = discover_antigravity_models(home_dir);
    if raw_model.eq_ignore_ascii_case("orchestrator") {
        let cfg = read_agy_global_model_config_with_models(&agy_home, &models);
        if let Some(orch) = cfg.orchestrator {
            if orch.planner.to_ascii_lowercase().contains("carbon") {
                return Some("gemini-pro-orchestrator-carbon".into());
            }
        }
    }
    let (native, _) = resolve_agy_model_id_and_label(&models, raw_model, thinking);
    if native.is_empty() {
        Some(raw_model.to_owned())
    } else {
        Some(native)
    }
}

pub(super) fn discover_antigravity_models(home_dir: &Path) -> Vec<AgentModelInfo>
{
    let agy_home = agy_home_dir(home_dir);
    let (mut out, needs_refresh) = peek_agy_cli_models_cached(&agy_home);
    if needs_refresh {
        trigger_agy_cli_models_refresh_bg(agy_home.clone());
    }
    if out.is_empty() {
        out = fallback_antigravity_models();
    }

    let cfg = read_agy_global_model_config_with_models(&agy_home, &out);
    if let Some(orch_cfg) = &cfg.orchestrator {
        if let Some(orch) = out.iter_mut().find(|m| m.is_orchestrator) {
            orch.orchestrator_planner = Some(orch_cfg.planner.clone());
            orch.orchestrator_executor = Some(orch_cfg.executor.clone());
        }
    }

    if let Some(active_base) = cfg.model.as_deref() {
        if let Some(pos) = out.iter().position(|m| m.id == active_base) {
            for m in out.iter_mut() {
                m.is_default = false;
            }
            out[pos].is_default = true;
            if let Some(t) = cfg.reasoning_effort.as_deref() {
                if out[pos].supported_thinking_levels.iter().any(|l| l == t) {
                    out[pos].default_thinking = Some(t.to_owned());
                }
            }
            return out;
        }
    }
    if !out.is_empty() && !out.iter().any(|m| m.is_default) {
        out[0].is_default = true;
    }
    out
}
