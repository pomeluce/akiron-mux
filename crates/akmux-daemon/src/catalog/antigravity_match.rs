//! Antigravity model reference normalization and native ID / display label formatting.

use akmux_protocol::*;

use super::antigravity_parse::split_agy_model_variant;

/// Normalizes a native ID or human-readable Antigravity label (e.g. `"Gemini Neon (XHigh)"`,
/// `"Gemini 4 Neon (High)"`, `"gemini-4-neon-xhigh"`, `"Orchestrator (Neon)"`) into
/// `(grouped_base_id, optional_tier)` against the live `agy models` list (`#2`, `#8`).
pub fn match_agy_model_ref(raw: &str, models: &[AgentModelInfo]) -> (String, Option<String>)
{
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower == "orchestrator" || lower.contains("orchestrator") {
        return ("orchestrator".into(), None);
    }

    // 1. Direct native variant ID match (e.g. `gemini-4-neon-xhigh`)
    for m in models {
        if m.is_orchestrator {
            continue;
        }
        if m.id.eq_ignore_ascii_case(trimmed) {
            return (m.id.clone(), m.default_thinking.clone());
        }
        for (tier, native_id) in &m.thinking_model_ids {
            if native_id.eq_ignore_ascii_case(trimmed) {
                return (m.id.clone(), Some(tier.clone()));
            }
        }
    }

    // 2. Parse tier from either `-tier` suffix or `(Tier)` parenthetical
    let (base_raw, tier_opt) = if let Some((b, t)) = split_agy_display_variant(trimmed) {
        (b, Some(t.to_owned()))
    } else {
        let (b, t) = split_agy_model_variant(trimmed);
        (b.to_owned(), t.map(ToOwned::to_owned))
    };
    let norm_base = normalize_agy_match_key(&base_raw);
    for m in models {
        if m.is_orchestrator {
            continue;
        }
        if normalize_agy_match_key(&m.id) == norm_base || normalize_agy_match_key(&m.display_name) == norm_base {
            let tier = tier_opt.or_else(|| m.default_thinking.clone());
            return (m.id.clone(), tier);
        }
    }
    // 3. Relaxed match ignoring numeric generation token differences (e.g. `"Gemini 4 Neon"` <-> `"Gemini Neon"`)
    let norm_relaxed = normalize_agy_match_key_relaxed(&base_raw);
    for m in models {
        if m.is_orchestrator {
            continue;
        }
        if normalize_agy_match_key_relaxed(&m.id) == norm_relaxed || normalize_agy_match_key_relaxed(&m.display_name) == norm_relaxed {
            let tier = tier_opt.or_else(|| m.default_thinking.clone());
            return (m.id.clone(), tier);
        }
    }
    (base_raw, tier_opt)
}

fn normalize_agy_match_key(s: &str) -> String
{
    s.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_agy_match_key_relaxed(s: &str) -> String
{
    normalize_agy_match_key(s)
        .split_whitespace()
        .filter(|tok| !tok.chars().all(|c| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_agy_display_variant(display: &str) -> Option<(String, &'static str)>
{
    let trimmed = display.trim();
    for (suffix, tier) in [
        (" (XHigh)", "xhigh"),
        (" (High)", "high"),
        (" (Medium)", "medium"),
        (" (Low)", "low"),
        (" (Minimal)", "minimal"),
        (" (Max)", "max"),
        (" (Ultra)", "ultra"),
    ] {
        if trimmed.len() > suffix.len() && trimmed[trimmed.len() - suffix.len()..].eq_ignore_ascii_case(suffix) {
            return Some((trimmed[..trimmed.len() - suffix.len()].trim().to_owned(), tier));
        }
    }
    None
}

fn format_tier_title_case(tier: &str) -> &'static str
{
    match tier.to_ascii_lowercase().as_str() {
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "XHigh",
        "max" => "Max",
        "ultra" => "Ultra",
        _ => "High",
    }
}

/// Formats `(model_id, tier)` into the native CLI model ID and display label written to `settings.json`.
pub(super) fn resolve_agy_model_id_and_label(models: &[AgentModelInfo], model_ref: &str, tier: Option<&str>) -> (String, String)
{
    let (base_id, parsed_tier) = match_agy_model_ref(model_ref, models);
    let eff_tier = tier.map(|t| t.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).or(parsed_tier);

    if base_id == "orchestrator" {
        if let Some(orch) = models.iter().find(|m| m.is_orchestrator) {
            let native = orch
                .thinking_model_ids
                .get("default")
                .or_else(|| orch.thinking_model_ids.values().next())
                .cloned()
                .unwrap_or_else(|| "gemini-pro-orchestrator-neon".into());
            let label = if native.contains("neon") {
                "Orchestrator (Neon)".to_owned()
            } else {
                "Orchestrator (Carbon)".to_owned()
            };
            return (native, label);
        }
        return ("gemini-pro-orchestrator-neon".into(), "Orchestrator (Neon)".into());
    }

    if let Some(entry) = models.iter().find(|m| !m.is_orchestrator && m.id == base_id) {
        let chosen_tier = eff_tier
            .as_deref()
            .filter(|t| entry.thinking_model_ids.contains_key(*t))
            .or(entry.default_thinking.as_deref())
            .or_else(|| entry.supported_thinking_levels.first().map(String::as_str));
        if let Some(t) = chosen_tier {
            let native = entry.thinking_model_ids.get(t).cloned().unwrap_or_else(|| format!("{}-{t}", entry.id));
            let label = format!("{} ({})", entry.display_name, format_tier_title_case(t));
            return (native, label);
        }
        return (entry.id.clone(), entry.display_name.clone());
    }
    (model_ref.trim().to_owned(), model_ref.trim().to_owned())
}
