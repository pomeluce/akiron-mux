//! Pi Coding Agent model catalog discovery from provider profiles, `models.json`, and built-in defaults.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use akmux_protocol::*;
use serde_json::Value;

pub(super) fn discover_pi_models(home_dir: &Path, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>
{
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    // 1. Active Provider Profile models
    if let Some(snap) = snapshots.iter().find(|s| s.agent == AgentKind::Pi) {
        if let Some(active_id) = snap.active_profile_id.as_deref() {
            if let Some(prof) = snap.profiles.iter().find(|p| p.id == active_id) {
                if let Some(pi) = &prof.pi {
                    for m in &pi.models {
                        let full_id = format!("{}/{}", pi.provider_id, m.id);
                        if seen.insert(full_id.clone()) {
                            out.push(AgentModelInfo {
                                id: full_id,
                                provider: Some(pi.provider_id.clone()),
                                display_name: m.name.clone().unwrap_or_else(|| m.id.clone()),
                                description: format!("Pi provider `{}` ({})", pi.provider_id, m.api.as_deref().unwrap_or(&pi.api)),
                                context_window: m.context_window,
                                default_thinking: if m.reasoning { Some("medium".into()) } else { Some("off".into()) },
                                supported_thinking_levels: if m.reasoning {
                                    vec!["off".into(), "minimal".into(), "low".into(), "medium".into(), "high".into(), "xhigh".into(), "max".into()]
                                } else {
                                    vec!["off".into()]
                                },
                                thinking_model_ids: BTreeMap::new(),
                                is_default: out.is_empty(),
                                is_orchestrator: false,
                                orchestrator_planner: None,
                                orchestrator_executor: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // 2. Native ~/.pi/agent/models.json
    let pi_dir = std::env::var_os("PI_CODING_AGENT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home_dir.join(".pi/agent"));
    if let Ok(raw) = fs::read_to_string(pi_dir.join("models.json")) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(providers) = val.get("providers").and_then(Value::as_object) {
                for (prov_id, prov_val) in providers {
                    if let Some(models) = prov_val.get("models").and_then(Value::as_array) {
                        for m in models {
                            let Some(mid) = m.get("id").and_then(Value::as_str) else {
                                continue;
                            };
                            let full_id = format!("{prov_id}/{mid}");
                            if !seen.insert(full_id.clone()) {
                                continue;
                            }
                            let reasoning = m.get("reasoning").and_then(Value::as_bool).unwrap_or(true);
                            out.push(AgentModelInfo {
                                id: full_id,
                                provider: Some(prov_id.clone()),
                                display_name: m.get("name").and_then(Value::as_str).unwrap_or(mid).to_owned(),
                                description: format!("Pi models.json ({prov_id})"),
                                context_window: m.get("contextWindow").and_then(Value::as_u64),
                                default_thinking: if reasoning { Some("medium".into()) } else { Some("off".into()) },
                                supported_thinking_levels: if reasoning {
                                    vec!["off".into(), "minimal".into(), "low".into(), "medium".into(), "high".into(), "xhigh".into(), "max".into()]
                                } else {
                                    vec!["off".into()]
                                },
                                thinking_model_ids: BTreeMap::new(),
                                is_default: out.is_empty(),
                                is_orchestrator: false,
                                orchestrator_planner: None,
                                orchestrator_executor: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // 3. Sensible defaults when Pi uses OAuth/built-in provider catalog
    if out.is_empty() {
        for (id, name, provider, cw) in [
            ("anthropic/claude-sonnet-4-5", "Claude Sonnet 4.5", "anthropic", 200_000),
            ("openai/gpt-5.4", "GPT-5.4", "openai", 200_000),
            ("google/gemini-2.5-pro", "Gemini 2.5 Pro", "google", 1_000_000),
        ] {
            out.push(AgentModelInfo {
                id: id.into(),
                provider: Some(provider.into()),
                display_name: name.into(),
                description: format!("Pi built-in provider ({provider})"),
                context_window: Some(cw),
                default_thinking: Some("medium".into()),
                supported_thinking_levels: vec!["off".into(), "minimal".into(), "low".into(), "medium".into(), "high".into(), "xhigh".into()],
                thinking_model_ids: BTreeMap::new(),
                is_default: out.is_empty(),
                is_orchestrator: false,
                orchestrator_planner: None,
                orchestrator_executor: None,
            });
        }
    }
    out
}
