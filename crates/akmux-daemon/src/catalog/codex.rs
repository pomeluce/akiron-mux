//! Codex model catalog discovery from `config.toml`, provider profiles, and `models_cache.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use akmux_protocol::*;
use serde_json::Value;

use super::tier_sort_rank;

fn normalize_codex_thinking_levels(mut levels: Vec<String>) -> Vec<String>
{
    let mut out = Vec::new();
    for lv in levels.drain(..) {
        let norm = lv.trim().to_ascii_lowercase();
        if !norm.is_empty() && !out.iter().any(|x| x == &norm) {
            out.push(norm);
        }
    }
    if out.is_empty() {
        out = vec!["low".into(), "medium".into(), "high".into(), "xhigh".into(), "max".into(), "ultra".into()];
    }
    if !out.iter().any(|l| l == "persistent") {
        out.push("persistent".into());
    }
    out.sort_by_key(|t| tier_sort_rank(t));
    out
}

pub(super) fn discover_codex_models(home_dir: &Path, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>
{
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    let codex_home = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir.join(".codex"));
    let codex_cfg = read_codex_config_toml(&codex_home, home_dir);

    // 1. Authoritative custom `model_catalog_json` configured directly in `~/.codex/config.toml`
    //    (matching `codex` CLI's own `/model` picker when using a custom `model_provider`).
    if let Some(catalog_path) = codex_cfg.catalog_path.as_deref() {
        let provider_label = codex_cfg.provider_label.clone().or_else(|| codex_cfg.provider_id.clone());
        parse_codex_catalog_file(catalog_path, provider_label.as_deref(), codex_cfg.default_model.as_deref(), &mut seen, &mut out);
        if !out.is_empty() {
            ensure_default_model_selected(&mut out, codex_cfg.default_model.as_deref(), codex_cfg.default_effort.as_deref(), provider_label.as_deref());
            return out;
        }
    }

    // 2. Active custom catalog configured via AkironMux Provider Profile
    if let Some(snap) = snapshots.iter().find(|s| s.agent == AgentKind::Codex) {
        if let Some(active_id) = snap.active_profile_id.as_deref() {
            if let Some(prof) = snap.profiles.iter().find(|p| p.id == active_id) {
                if let Some(cat) = prof.codex.as_ref().and_then(|c| c.catalog.as_ref()) {
                    for m in &cat.models {
                        if seen.insert(m.slug.clone()) {
                            let raw_levels: Vec<String> = m.supported_reasoning_levels.iter().map(|l| l.effort.clone()).collect();
                            let levels = normalize_codex_thinking_levels(raw_levels);
                            out.push(AgentModelInfo {
                                id: m.slug.clone(),
                                provider: Some(prof.name.clone()),
                                display_name: m.display_name.clone().unwrap_or_else(|| m.slug.clone()),
                                description: m.description.clone().unwrap_or_default(),
                                context_window: m.context_window,
                                default_thinking: m.default_reasoning_level.clone().or_else(|| Some("medium".into())),
                                supported_thinking_levels: levels,
                                thinking_model_ids: BTreeMap::new(),
                                is_default: m.is_default,
                                is_orchestrator: false,
                                orchestrator_planner: None,
                                orchestrator_executor: None,
                            });
                        }
                    }
                    if !out.is_empty() {
                        ensure_default_model_selected(&mut out, codex_cfg.default_model.as_deref(), codex_cfg.default_effort.as_deref(), Some(&prof.name));
                        return out;
                    }
                }
            }
        }
    }

    // 3. Official native Codex `models_cache.json`
    parse_codex_catalog_file(
        &codex_home.join("models_cache.json"),
        Some("OpenAI Codex"),
        codex_cfg.default_model.as_deref(),
        &mut seen,
        &mut out,
    );

    if let Some(def_model) = codex_cfg.default_model.as_deref() {
        ensure_default_model_selected(
            &mut out,
            Some(def_model),
            codex_cfg.default_effort.as_deref(),
            codex_cfg.provider_label.as_deref().or(Some("OpenAI Codex")),
        );
    }

    if out.is_empty() {
        out.push(AgentModelInfo {
            id: "gpt-5.4".into(),
            provider: Some("OpenAI Codex".into()),
            display_name: "GPT-5.4".into(),
            description: "Default Codex reasoning model".into(),
            context_window: Some(200_000),
            default_thinking: Some("medium".into()),
            supported_thinking_levels: vec![
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
                "max".into(),
                "ultra".into(),
                "persistent".into(),
            ],
            thinking_model_ids: BTreeMap::new(),
            is_default: true,
            is_orchestrator: false,
            orchestrator_planner: None,
            orchestrator_executor: None,
        });
    }
    out
}

#[derive(Default)]
struct CodexConfigHints
{
    provider_id: Option<String>,
    provider_label: Option<String>,
    default_model: Option<String>,
    default_effort: Option<String>,
    catalog_path: Option<PathBuf>,
}

fn read_codex_config_toml(codex_home: &Path, home_dir: &Path) -> CodexConfigHints
{
    let mut hints = CodexConfigHints::default();
    let Ok(raw) = fs::read_to_string(codex_home.join("config.toml")) else {
        return hints;
    };
    let Ok(doc) = raw.parse::<toml_edit::DocumentMut>() else {
        return hints;
    };
    hints.provider_id = doc.get("model_provider").and_then(|v| v.as_str()).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    hints.default_model = doc.get("model").and_then(|v| v.as_str()).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    hints.default_effort = doc
        .get("model_reasoning_effort")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if let Some(pid) = hints.provider_id.as_deref() {
        hints.provider_label = doc
            .get("model_providers")
            .and_then(|t| t.get(pid))
            .and_then(|p| p.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
    }
    if let Some(cat_str) = doc.get("model_catalog_json").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        let resolved = if let Some(rest) = cat_str.strip_prefix("~/") {
            home_dir.join(rest)
        } else {
            let p = PathBuf::from(cat_str);
            if p.is_absolute() {
                p
            } else {
                codex_home.join(p)
            }
        };
        hints.catalog_path = Some(resolved);
    }
    hints
}

fn parse_codex_catalog_file(path: &Path, provider_name: Option<&str>, default_model: Option<&str>, seen: &mut BTreeSet<String>, out: &mut Vec<AgentModelInfo>)
{
    const MAX_CATALOG_BYTES: u64 = 4 * 1024 * 1024;
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if !meta.is_file() || meta.len() > MAX_CATALOG_BYTES {
        return;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let arr = val.get("models").and_then(Value::as_array).or_else(|| val.as_array());
    let Some(models) = arr else {
        return;
    };
    for m in models {
        let vis = m.get("visibility").and_then(Value::as_str).unwrap_or("list");
        if vis == "hide" {
            continue;
        }
        let Some(slug) = m.get("slug").or_else(|| m.get("id")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !seen.insert(slug.to_owned()) {
            continue;
        }
        let raw_levels = m
            .get("supported_reasoning_levels")
            .or_else(|| m.get("supported_reasoning_efforts"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|item| item.get("effort").and_then(Value::as_str).or_else(|| item.as_str()).map(ToOwned::to_owned))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let levels = normalize_codex_thinking_levels(raw_levels);
        let display = m
            .get("display_name")
            .or_else(|| m.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(slug)
            .to_owned();
        let cw = m.get("context_window").or_else(|| m.get("model_context_window")).and_then(Value::as_u64);
        let def_effort = m
            .get("default_reasoning_level")
            .or_else(|| m.get("default_reasoning_effort"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let is_default = default_model.is_some_and(|dm| dm == slug) || m.get("is_default").and_then(Value::as_bool).unwrap_or(false);
        out.push(AgentModelInfo {
            id: slug.to_owned(),
            provider: m
                .get("provider")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .or_else(|| provider_name.map(ToOwned::to_owned)),
            display_name: display,
            description: m.get("description").and_then(Value::as_str).unwrap_or("").to_owned(),
            context_window: cw,
            default_thinking: def_effort,
            supported_thinking_levels: levels,
            thinking_model_ids: BTreeMap::new(),
            is_default,
            is_orchestrator: false,
            orchestrator_planner: None,
            orchestrator_executor: None,
        });
    }
}

fn ensure_default_model_selected(out: &mut Vec<AgentModelInfo>, default_model: Option<&str>, default_effort: Option<&str>, provider: Option<&str>)
{
    if let Some(dm) = default_model.filter(|s| !s.trim().is_empty()) {
        if let Some(pos) = out.iter().position(|m| m.id == dm) {
            for m in out.iter_mut() {
                m.is_default = false;
            }
            out[pos].is_default = true;
            if let Some(eff) = default_effort {
                if out[pos].supported_thinking_levels.iter().any(|l| l == eff) {
                    out[pos].default_thinking = Some(eff.to_owned());
                }
            }
            return;
        }
        for m in out.iter_mut() {
            m.is_default = false;
        }
        out.insert(
            0,
            AgentModelInfo {
                id: dm.to_owned(),
                provider: provider.map(ToOwned::to_owned),
                display_name: dm.to_owned(),
                description: "Configured in Codex config.toml".into(),
                context_window: Some(200_000),
                default_thinking: default_effort.map(ToOwned::to_owned).or_else(|| Some("medium".into())),
                supported_thinking_levels: vec![
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                    "xhigh".into(),
                    "max".into(),
                    "ultra".into(),
                    "persistent".into(),
                ],
                thinking_model_ids: BTreeMap::new(),
                is_default: true,
                is_orchestrator: false,
                orchestrator_planner: None,
                orchestrator_executor: None,
            },
        );
        return;
    }
    if !out.is_empty() && !out.iter().any(|m| m.is_default) {
        out[0].is_default = true;
    }
}
