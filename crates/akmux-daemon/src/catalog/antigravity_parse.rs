//! Antigravity CLI `agy models` process probing, caching, ANSI stripping, and variant grouping.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use akmux_protocol::*;

use super::tier_sort_rank;

pub(super) fn fallback_antigravity_models() -> Vec<AgentModelInfo>
{
    let raw = "\
gemini-4-neon-high            Gemini Neon (High)
gemini-4-neon-xhigh           Gemini Neon (XHigh)
gemini-4-neon-medium          Gemini Neon (Medium)
gemini-4-neon-low             Gemini Neon (Low)
gemini-4-carbon-medium        Gemini Carbon (Medium)
gemini-4-carbon-high          Gemini Carbon (High)
gemini-4-carbon-low           Gemini Carbon (Low)
gemini-helium-high            Gemini Helium (High)
gemini-helium-xhigh           Gemini Helium (XHigh)
gemini-helium-medium          Gemini Helium (Medium)
gemini-helium-low             Gemini Helium (Low)
gemini-4-hydrogen-high        Gemini Hydrogen (High)
gemini-4-hydrogen-xhigh       Gemini Hydrogen (XHigh)
gemini-4-hydrogen-medium      Gemini Hydrogen (Medium)
gemini-4-hydrogen-low         Gemini Hydrogen (Low)
gemini-pro-orchestrator-neon  Orchestrator (Neon)
gemini-pro-orchestrator       Orchestrator (Carbon)
claude-opus-5-5-low           Claude Opus 5.5 (Low)
claude-opus-5-5-medium        Claude Opus 5.5 (Medium)
claude-opus-5-5-high          Claude Opus 5.5 (High)
claude-sonnet-5-5-low         Claude Sonnet 5.5 (Low)
claude-sonnet-5-5-medium      Claude Sonnet 5.5 (Medium)
claude-sonnet-5-5-high        Claude Sonnet 5.5 (High)
";
    parse_agy_models_output(raw)
}

type AgyModelsCache = Option<(PathBuf, Instant, bool, Vec<AgentModelInfo>)>;

static AGY_MODELS_CACHE: OnceLock<Mutex<AgyModelsCache>> = OnceLock::new();
static AGY_MODELS_REFRESHING: AtomicBool = AtomicBool::new(false);

fn agy_models_cache() -> &'static Mutex<AgyModelsCache>
{
    AGY_MODELS_CACHE.get_or_init(|| Mutex::new(None))
}

/// Non-blocking cache read for Antigravity models (`#7`).
/// Returns `(cached_models, needs_background_refresh)` in microseconds without ever spawning `agy models`.
pub(super) fn peek_agy_cli_models_cached(agy_home: &Path) -> (Vec<AgentModelInfo>, bool)
{
    if let Ok(guard) = agy_models_cache().lock() {
        if let Some((cached_home, fetched_at, is_positive, models)) = guard.as_ref() {
            if cached_home == agy_home {
                let ttl = if *is_positive { Duration::from_secs(300) } else { Duration::from_secs(45) };
                return (models.clone(), fetched_at.elapsed() >= ttl);
            }
        }
    }
    (Vec::new(), true)
}

/// Refreshes the Antigravity model catalog asynchronously on a detached worker thread (at most one in flight).
pub(super) fn trigger_agy_cli_models_refresh_bg(agy_home: PathBuf)
{
    if AGY_MODELS_REFRESHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("akmux-agy-models".into()).spawn(move || {
        let _ = query_agy_cli_models_now(&agy_home);
        AGY_MODELS_REFRESHING.store(false, Ordering::SeqCst);
    });
}

pub(super) fn query_agy_cli_models_cached(agy_home: &Path) -> Vec<AgentModelInfo>
{
    let (models, needs_refresh) = peek_agy_cli_models_cached(agy_home);
    if !needs_refresh {
        return models;
    }
    query_agy_cli_models_now(agy_home)
}

fn query_agy_cli_models_now(agy_home: &Path) -> Vec<AgentModelInfo>
{
    let cache = agy_models_cache();

    let mut cmd = crate::process_util::std_background_command("agy");
    cmd.arg("models")
        .env("AGY_HOME", agy_home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let parsed = match cmd.spawn() {
        Ok(mut child) => {
            // Drain stdout concurrently on a reader thread so large output (>64 KiB) never deadlocks the pipe (`P1-5`).
            let stdout_handle = child.stdout.take().map(|pipe| {
                std::thread::spawn(move || {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    let _ = pipe.take(1024 * 1024).read_to_end(&mut buf);
                    buf
                })
            });
            let deadline = Instant::now() + Duration::from_secs(12);
            let mut exit_status = None;
            while Instant::now() < deadline {
                if let Ok(Some(st)) = child.try_wait() {
                    exit_status = Some(st);
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            if exit_status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                Vec::new()
            } else if exit_status.is_some_and(|st| st.success()) {
                let bytes = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
                parse_agy_models_output(&String::from_utf8_lossy(&bytes))
            } else {
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                Vec::new()
            }
        }
        Err(_) => Vec::new(),
    };
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((agy_home.to_path_buf(), Instant::now(), !parsed.is_empty(), parsed.clone()));
    }
    parsed
}

fn strip_ansi_escapes(s: &str) -> String
{
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for nc in chars.by_ref() {
                if ('@'..='~').contains(&nc) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn split_agy_model_variant(id: &str) -> (&str, Option<&'static str>)
{
    let lower = id.to_ascii_lowercase();
    for (suffix, tier) in [
        ("-xhigh", "xhigh"),
        ("-high", "high"),
        ("-medium", "medium"),
        ("-low", "low"),
        ("-minimal", "minimal"),
        ("-max", "max"),
        ("-ultra", "ultra"),
    ] {
        if lower.ends_with(suffix) && id.len() > suffix.len() {
            return (&id[..id.len() - suffix.len()], Some(tier));
        }
    }
    (id, None)
}

fn strip_tier_parenthetical(display: &str) -> String
{
    let trimmed = display.trim();
    for suffix in [
        " (XHigh)",
        " (High)",
        " (Medium)",
        " (Low)",
        " (Minimal)",
        " (Max)",
        " (Ultra)",
        " (xhigh)",
        " (high)",
        " (medium)",
        " (low)",
        " (ultra)",
    ] {
        if let Some(base) = trimmed.strip_suffix(suffix) {
            return base.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

/// Parses `agy models` stdout (supporting both tab-delimited and space-aligned columns,
/// plus `\r` spinner progress lines), groups tier variants (`-low`/`-medium`/`-high`/`-xhigh`)
/// under their base model family, and merges all `orchestrator` entries into a single
/// `Orchestrator` reasoning mode (`#2`, `#4`).
pub(crate) fn parse_agy_models_output(stdout: &str) -> Vec<AgentModelInfo>
{
    let mut out: Vec<AgentModelInfo> = Vec::new();
    let mut index_by_base: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen_raw = BTreeSet::new();
    let mut orchestrator_variants: BTreeMap<String, String> = BTreeMap::new();

    for raw_line in stdout.lines() {
        // Spinner prefixes may end with `\r`; keep the final segment after `\r`
        let last_cr = raw_line.rsplit('\r').next().unwrap_or(raw_line);
        let cleaned = strip_ansi_escapes(last_cr);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() || trimmed.contains("Fetching available models") || trimmed.eq_ignore_ascii_case("ID\tNAME") {
            continue;
        }
        let parsed_pair: Option<(&str, &str)> = if let Some((a, b)) = trimmed.split_once('\t') {
            Some((a.trim(), b.trim()))
        } else {
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            match (parts.next(), parts.next()) {
                (Some(a), Some(b)) if !a.is_empty() && !b.trim().is_empty() => Some((a.trim(), b.trim())),
                _ => None,
            }
        };
        let Some((id, display)) = parsed_pair else {
            continue;
        };
        if id.is_empty()
            || display.is_empty()
            || id.starts_with('-')
            || id.eq_ignore_ascii_case("id")
            || id.eq_ignore_ascii_case("model")
            || id.eq_ignore_ascii_case("model_id")
            || id.chars().all(|c| c == '-' || c == '=' || c == '_')
            || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'))
            || !seen_raw.insert(id.to_owned())
        {
            continue;
        }

        // Collapse `gemini-pro-orchestrator-neon`, `gemini-pro-orchestrator`, etc. into ONE Orchestrator mode (`#2`).
        let lower_id = id.to_ascii_lowercase();
        let lower_disp = display.to_ascii_lowercase();
        if lower_id.contains("orchestrator") || lower_disp.starts_with("orchestrator") {
            if lower_id.contains("neon") || !orchestrator_variants.contains_key("default") {
                orchestrator_variants.insert("default".into(), id.to_owned());
            }
            orchestrator_variants.insert(id.to_owned(), id.to_owned());
            continue;
        }

        let (base_id, tier_opt) = split_agy_model_variant(id);
        let base_display = if tier_opt.is_some() { strip_tier_parenthetical(display) } else { display.to_owned() };
        let lower_base = base_id.to_ascii_lowercase();
        let cw = if lower_base.contains("claude") { Some(200_000) } else { Some(1_000_000) };

        if let Some(&idx) = index_by_base.get(base_id) {
            if let Some(tier) = tier_opt {
                let item = &mut out[idx];
                item.thinking_model_ids.insert(tier.to_owned(), id.to_owned());
                if !item.supported_thinking_levels.iter().any(|t| t == tier) {
                    item.supported_thinking_levels.push(tier.to_owned());
                }
            }
        } else {
            let mut thinking_model_ids = BTreeMap::new();
            let mut supported_thinking_levels = Vec::new();
            let default_thinking = if let Some(tier) = tier_opt {
                thinking_model_ids.insert(tier.to_owned(), id.to_owned());
                supported_thinking_levels.push(tier.to_owned());
                Some(tier.to_owned())
            } else {
                None
            };
            let idx = out.len();
            index_by_base.insert(base_id.to_owned(), idx);
            out.push(AgentModelInfo {
                id: base_id.to_owned(),
                provider: Some("Antigravity".into()),
                display_name: base_display,
                description: "Antigravity CLI model".into(),
                context_window: cw,
                default_thinking,
                supported_thinking_levels,
                thinking_model_ids,
                is_default: idx == 0,
                is_orchestrator: false,
                orchestrator_planner: None,
                orchestrator_executor: None,
            });
        }
    }

    // Order each model's effort tiers cleanly (`low < medium < high < xhigh`) and prefer `high` or `medium` as default
    for item in &mut out {
        item.supported_thinking_levels.sort_by_key(|t| tier_sort_rank(t));
        if !item.supported_thinking_levels.is_empty() {
            let preferred = ["high", "medium", "low", "xhigh"]
                .into_iter()
                .find(|t| item.supported_thinking_levels.iter().any(|x| x == t))
                .map(ToOwned::to_owned)
                .or_else(|| item.supported_thinking_levels.first().cloned());
            item.default_thinking = preferred;
        }
    }

    if !orchestrator_variants.is_empty() {
        out.push(AgentModelInfo {
            id: "orchestrator".into(),
            provider: Some("Antigravity".into()),
            display_name: "Orchestrator".into(),
            description: "Multi-model Planner & Executor reasoning mode".into(),
            context_window: Some(1_000_000),
            default_thinking: None,
            supported_thinking_levels: Vec::new(),
            thinking_model_ids: orchestrator_variants,
            is_default: false,
            is_orchestrator: true,
            orchestrator_planner: None,
            orchestrator_executor: None,
        });
    }
    out
}
