//! Official account quota / rate-limit query engine for Codex and Antigravity (`#1`).
//!
//! Only queries enabled agents whose active authentication is `ProviderAuthKind::Official`
//! (never queries third-party API providers). Results are cached briefly to keep UI responsive.

use std::collections::{BTreeSet, HashSet};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use akmux_protocol::*;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const QUOTA_CACHE_TTL: Duration = Duration::from_secs(60);
const CLI_QUERY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct OfficialQuotaCache
{
    inner: Mutex<Option<(Instant, Vec<OfficialAccountQuotaDto>)>>,
}

impl OfficialQuotaCache
{
    pub(crate) fn get_fresh(&self) -> Option<Vec<OfficialAccountQuotaDto>>
    {
        let guard = self.inner.lock().ok()?;
        let (ts, data) = guard.as_ref()?;
        if ts.elapsed() < QUOTA_CACHE_TTL {
            Some(data.clone())
        } else {
            None
        }
    }

    pub(crate) fn set(&self, data: Vec<OfficialAccountQuotaDto>)
    {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some((Instant::now(), data));
        }
    }
}

/// Queries official account quota snapshots for all enabled agents currently using Official auth.
pub(crate) async fn query_official_quotas(
    enabled_agents: &BTreeSet<AgentKind>,
    snapshots: &[AgentProviderSnapshot],
    cache: &OfficialQuotaCache,
    force_refresh: bool,
) -> Vec<OfficialAccountQuotaDto>
{
    let official_agents: Vec<(AgentKind, Option<String>)> = snapshots
        .iter()
        .filter(|snap| enabled_agents.contains(&snap.agent))
        .filter(|snap| snap.detection.installed)
        .filter(|snap| snap.auth.as_ref().is_some_and(|a| a.kind == ProviderAuthKind::Official))
        .filter(|snap| matches!(snap.agent, AgentKind::Codex | AgentKind::Antigravity))
        .map(|snap| (snap.agent, snap.detection.executable.clone()))
        .collect();

    if official_agents.is_empty() {
        cache.set(Vec::new());
        return Vec::new();
    }

    if !force_refresh {
        if let Some(cached) = cache.get_fresh() {
            let expected: HashSet<AgentKind> = official_agents.iter().map(|(a, _)| *a).collect();
            let cached_set: HashSet<AgentKind> = cached.iter().map(|q| q.agent).collect();
            if expected == cached_set {
                return cached;
            }
        }
    }

    let mut handles = Vec::new();
    for (agent, exe) in official_agents {
        handles.push(tokio::spawn(async move {
            match agent {
                AgentKind::Antigravity => query_antigravity_quota(exe.as_deref()).await,
                AgentKind::Codex => query_codex_quota(exe.as_deref()).await,
                AgentKind::Pi => OfficialAccountQuotaDto {
                    agent,
                    plan_label: None,
                    credits_summary: None,
                    groups: Vec::new(),
                    updated_at: Some(chrono::Utc::now().to_rfc3339()),
                    error: None,
                },
            }
        }));
    }

    let mut out = Vec::new();
    for handle in handles {
        if let Ok(item) = handle.await {
            out.push(item);
        }
    }
    out.sort_by_key(|q| match q.agent {
        AgentKind::Codex => 0,
        AgentKind::Antigravity => 1,
        AgentKind::Pi => 2,
    });
    cache.set(out.clone());
    out
}

async fn query_antigravity_quota(exe_override: Option<&str>) -> OfficialAccountQuotaDto
{
    let bin = exe_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| crate::process_util::resolve_cli_executable("agy").map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "agy".into());

    let mut cmd = crate::process_util::tokio_background_command(&bin);
    cmd.args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let now = chrono::Utc::now().to_rfc3339();
    match tokio::time::timeout(CLI_QUERY_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            match parse_agy_usage_json(&stdout, Some(now.clone())) {
                Ok(dto) => dto,
                Err(err) => quota_error(AgentKind::Antigravity, err, now),
            }
        }
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let msg = if stderr.is_empty() {
                format!("agy usage exited with {}", output.status)
            } else {
                stderr
            };
            quota_error(AgentKind::Antigravity, msg, now)
        }
        Ok(Err(err)) => quota_error(AgentKind::Antigravity, format!("failed to run agy usage: {err}"), now),
        Err(_) => quota_error(AgentKind::Antigravity, "agy usage timed out".into(), now),
    }
}

async fn query_codex_quota(exe_override: Option<&str>) -> OfficialAccountQuotaDto
{
    let bin = exe_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| crate::process_util::resolve_cli_executable("codex").map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "codex".into());

    let now = chrono::Utc::now().to_rfc3339();
    match tokio::time::timeout(CLI_QUERY_TIMEOUT, query_codex_app_server_rate_limits(&bin)).await {
        Ok(Ok(payload)) => parse_codex_rate_limits_json(&payload, Some(now)),
        Ok(Err(err)) => quota_error(AgentKind::Codex, err, now),
        Err(_) => quota_error(AgentKind::Codex, "codex rate limit query timed out".into(), now),
    }
}

async fn query_codex_app_server_rate_limits(bin: &str) -> Result<Value, String>
{
    let mut cmd = crate::process_util::tokio_background_command(bin);
    cmd.args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("failed to spawn codex app-server: {e}"))?;
    let mut stdin = child.stdin.take().ok_or_else(|| "codex app-server stdin unavailable".to_owned())?;
    let stdout = child.stdout.take().ok_or_else(|| "codex app-server stdout unavailable".to_owned())?;
    let mut reader = BufReader::new(stdout).lines();

    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "clientInfo": { "name": "akmux-quota", "version": crate::daemon_version() }
        }
    });
    write_jsonl(&mut stdin, &init_req).await?;
    let _ = read_rpc_response(&mut reader, 1).await?;

    write_jsonl(&mut stdin, &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} })).await?;
    write_jsonl(&mut stdin, &json!({ "jsonrpc": "2.0", "id": 2, "method": "account/rateLimits/read", "params": {} })).await?;
    let result = read_rpc_response(&mut reader, 2).await;
    let _ = child.kill().await;
    result
}

async fn write_jsonl(stdin: &mut tokio::process::ChildStdin, val: &Value) -> Result<(), String>
{
    let mut line = serde_json::to_string(val).map_err(|e| e.to_string())?;
    line.push('\n');
    stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
    stdin.flush().await.map_err(|e| e.to_string())
}

async fn read_rpc_response(lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>, expected_id: u64) -> Result<Value, String>
{
    for _ in 0..64 {
        let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? else {
            return Err("codex app-server exited before responding".into());
        };
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if val.get("id").and_then(Value::as_u64) != Some(expected_id) {
            continue;
        }
        if let Some(err) = val.get("error") {
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("unknown codex rpc error");
            return Err(msg.to_owned());
        }
        return Ok(val.get("result").cloned().unwrap_or(Value::Null));
    }
    Err("codex app-server did not return expected response".into())
}

fn quota_error(agent: AgentKind, msg: String, updated_at: String) -> OfficialAccountQuotaDto
{
    OfficialAccountQuotaDto {
        agent,
        plan_label: None,
        credits_summary: None,
        groups: Vec::new(),
        updated_at: Some(updated_at),
        error: Some(msg),
    }
}

pub(crate) fn parse_agy_usage_json(raw: &str, updated_at: Option<String>) -> Result<OfficialAccountQuotaDto, String>
{
    let val: Value = serde_json::from_str(raw.trim()).map_err(|e| format!("invalid agy usage JSON: {e}"))?;
    let mut groups = Vec::new();
    if let Some(arr) = val.pointer("/command/data/groups").and_then(Value::as_array) {
        for g in arr {
            let name = g.get("name").and_then(Value::as_str).unwrap_or("Antigravity").to_owned();
            let mut buckets = Vec::new();
            if let Some(b_arr) = g.get("buckets").and_then(Value::as_array) {
                for b in b_arr {
                    let id = b.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
                    let label = b.get("name").and_then(Value::as_str).unwrap_or("Quota").to_owned();
                    let window = b.get("window").and_then(Value::as_str).unwrap_or_default().to_owned();
                    let frac = b.get("remaining_fraction").and_then(Value::as_f64).map(|f| f.clamp(0.0, 1.0) as f32);
                    let pct = frac.map(|f| (f * 100.0).round().clamp(0.0, 100.0) as u8);
                    let reset_at = b.get("reset_time").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
                    let detail = b.get("description").and_then(Value::as_str).map(ToOwned::to_owned);
                    buckets.push(QuotaBucketDto {
                        id,
                        label,
                        window,
                        remaining_fraction: frac,
                        remaining_percent: pct,
                        reset_at,
                        detail,
                    });
                }
            }
            if !buckets.is_empty() {
                groups.push(QuotaGroupDto { name, buckets });
            }
        }
    }
    Ok(OfficialAccountQuotaDto {
        agent: AgentKind::Antigravity,
        plan_label: None,
        credits_summary: None,
        groups,
        updated_at,
        error: None,
    })
}

pub(crate) fn parse_codex_rate_limits_json(val: &Value, updated_at: Option<String>) -> OfficialAccountQuotaDto
{
    let mut groups = Vec::new();
    let mut plan_label: Option<String> = None;
    let mut credits_summary: Option<String> = None;

    let mut snapshots: Vec<&Value> = Vec::new();
    if let Some(by_id) = val.get("rateLimitsByLimitId").and_then(Value::as_object) {
        for snap in by_id.values() {
            snapshots.push(snap);
        }
    }
    if snapshots.is_empty() {
        if let Some(primary_snap) = val.get("rateLimits") {
            snapshots.push(primary_snap);
        }
    }

    for (idx, snap) in snapshots.into_iter().enumerate() {
        if plan_label.is_none() {
            plan_label = snap
                .get("planType")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "unknown")
                .map(|s| s.to_ascii_uppercase());
        }
        if credits_summary.is_none() {
            if let Some(credits) = snap.get("credits").and_then(Value::as_object) {
                if credits.get("unlimited").and_then(Value::as_bool) == Some(true) {
                    credits_summary = Some("Unlimited".into());
                } else if let Some(bal) = credits.get("balance").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    credits_summary = Some(format!("Credits: {bal}"));
                }
            }
        }

        let group_name = snap
            .get("limitName")
            .and_then(Value::as_str)
            .or_else(|| snap.get("limitId").and_then(Value::as_str))
            .unwrap_or("Codex")
            .to_owned();
        let mut buckets = Vec::new();
        for (slot_key, default_window) in [("primary", "5h"), ("secondary", "weekly")] {
            if let Some(win) = snap.get(slot_key).and_then(Value::as_object) {
                let used_pct = win.get("usedPercent").and_then(Value::as_f64);
                let rem_frac = used_pct.map(|u| ((100.0 - u) / 100.0).clamp(0.0, 1.0) as f32);
                let rem_pct = rem_frac.map(|f| (f * 100.0).round().clamp(0.0, 100.0) as u8);
                let mins = win.get("windowDurationMins").and_then(Value::as_u64);
                let window_label = match mins {
                    Some(m) if m >= 24 * 60 => format!("{}d", m / (24 * 60)),
                    Some(m) if m >= 60 => format!("{}h", m / 60),
                    Some(m) => format!("{m}m"),
                    None => default_window.to_owned(),
                };
                let reset_at = win
                    .get("resetsAt")
                    .and_then(Value::as_i64)
                    .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                    .map(|dt| dt.to_rfc3339());
                buckets.push(QuotaBucketDto {
                    id: format!("codex-{idx}-{slot_key}"),
                    label: format!("{window_label} limit"),
                    window: window_label,
                    remaining_fraction: rem_frac,
                    remaining_percent: rem_pct,
                    reset_at,
                    detail: None,
                });
            }
        }
        if !buckets.is_empty() {
            groups.push(QuotaGroupDto { name: group_name, buckets });
        }
    }

    OfficialAccountQuotaDto {
        agent: AgentKind::Codex,
        plan_label,
        credits_summary,
        groups,
        updated_at,
        error: None,
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn parses_agy_usage_json_snapshot()
    {
        let raw = r#"{"command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.65,"reset_time":"2027-01-02T14:11:45Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.7436,"reset_time":"2026-12-30T11:55:37Z"}]}]}}}"#;
        let dto = parse_agy_usage_json(raw, None).unwrap();
        assert_eq!(dto.agent, AgentKind::Antigravity);
        assert_eq!(dto.groups.len(), 1);
        assert_eq!(dto.groups[0].buckets[0].remaining_percent, Some(65));
        assert_eq!(dto.groups[0].buckets[1].remaining_percent, Some(74));
    }

    #[test]
    fn parses_codex_rate_limits_snapshot()
    {
        let val = json!({
            "rateLimits": {
                "limitId": "codex",
                "limitName": "Codex",
                "planType": "plus",
                "primary": { "usedPercent": 20, "windowDurationMins": 300, "resetsAt": 1798624800 },
                "secondary": { "usedPercent": 45, "windowDurationMins": 10080, "resetsAt": 1799229600 },
                "credits": { "hasCredits": true, "unlimited": false, "balance": "$12.50" }
            }
        });
        let dto = parse_codex_rate_limits_json(&val, None);
        assert_eq!(dto.agent, AgentKind::Codex);
        assert_eq!(dto.plan_label.as_deref(), Some("PLUS"));
        assert_eq!(dto.credits_summary.as_deref(), Some("Credits: $12.50"));
        assert_eq!(dto.groups[0].buckets[0].remaining_percent, Some(80));
        assert_eq!(dto.groups[0].buckets[0].window, "5h");
        assert_eq!(dto.groups[0].buckets[1].remaining_percent, Some(55));
        assert_eq!(dto.groups[0].buckets[1].window, "7d");
    }
}
