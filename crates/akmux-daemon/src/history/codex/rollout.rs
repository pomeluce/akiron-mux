use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use akmux_protocol::*;
use serde_json::Value;

use crate::history::{classify_generic_tool, NativeSessionBundle};
use crate::storage::now_rfc3339;

/// Single-pass Codex rollout parser returning a `NativeSessionBundle`
/// so opening a large native session reads the `.jsonl` file ONCE instead of three times (`#11`).
pub fn parse_codex_rollout_bundle(path: &Path) -> Option<NativeSessionBundle>
{
    let file = File::open(path).ok()?;
    let mut turns = Vec::new();
    let mut current_items: Vec<CanonicalTimelineItem> = Vec::new();
    let mut turn_idx = 0usize;
    let mut last_user_text: Option<String> = None;
    let mut latest_usage: Option<ThreadContextUsage> = None;
    let mut last_known_window: Option<u64> = None;
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;

    for line in BufReader::with_capacity(128 * 1024, file).lines().map_while(Result::ok) {
        // Fast pre-filter skips ~45% of non-timeline records (`item_completed`, `token_usage_record`, `world_state`) before JSON parsing (`#7`).
        let is_resp = line.contains("\"response_item\"");
        if !is_resp {
            let is_relevant_meta = line.contains("\"turn_context\"")
                || line.contains("\"session_meta\"")
                || line.contains("\"compacted\"")
                || (line.contains("\"event_msg\"")
                    && (line.contains("\"token_count\"")
                        || line.contains("\"user_message\"")
                        || line.contains("\"context_compacted\"")
                        || line.contains("\"model\"")
                        || line.contains("\"effort\"")));
            if !is_relevant_meta {
                continue;
            }
        }
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let rtype = val["type"].as_str().unwrap_or("");
        let p = &val["payload"];
        let ptype = p["type"].as_str().unwrap_or("");

        if rtype == "turn_context" || rtype == "session_meta" || rtype == "event_msg" {
            update_codex_model_effort_from_payload(p, &mut model, &mut effort);
        }

        if rtype == "compacted" || (rtype == "event_msg" && ptype == "context_compacted") {
            // Reset stale pre-compaction `token_count` so compacted sessions never show 100% full (`#3`).
            let summary_est = p["message"].as_str().map(|m| (m.chars().count() / 3) as u64).unwrap_or(0);
            latest_usage = Some(ThreadContextUsage {
                used_tokens: summary_est,
                context_window: last_known_window,
                input_tokens: Some(summary_est),
                output_tokens: None,
                cached_tokens: None,
                estimated: true,
            });
            let already_marked_compact = current_items.last().is_some_and(|it| match it {
                CanonicalTimelineItem::ContextCompaction { .. } => true,
                CanonicalTimelineItem::UserMessage { text, .. } => classify_ephemeral_control_command(text) == Some(EphemeralCommandKind::Compact),
                _ => false,
            });
            if !already_marked_compact {
                if !current_items.is_empty() {
                    turn_idx += 1;
                    turns.push(Turn {
                        id: format!("hist-turn-{turn_idx}"),
                        parent_turn_id: None,
                        branch_info: None,
                        status: TurnStatus::Completed,
                        started_at: val["timestamp"].as_str().unwrap_or("").to_owned(),
                        completed_at: None,
                        items: std::mem::take(&mut current_items),
                        error: None,
                    });
                }
                current_items.push(CanonicalTimelineItem::ContextCompaction {
                    id: format!("compact-{}", turns.len() + 1),
                    status: ToolCallStatus::Completed,
                    tokens_before: None,
                    tokens_after: (summary_est > 0).then_some(summary_est),
                    error: None,
                });
            }
            continue;
        }

        if rtype == "event_msg" && ptype == "token_count" {
            if let Some(parsed) = parse_codex_token_count_usage(p) {
                if parsed.context_window.is_some() {
                    last_known_window = parsed.context_window;
                }
                latest_usage = Some(parsed);
            }
            continue;
        }

        // Prefer explicit `event_msg/user_message` when present (`TL-05b`)
        if rtype == "event_msg" && ptype == "user_message" {
            let raw = p["message"].as_str().or_else(|| p["text"].as_str()).unwrap_or("");
            if let Some(text) = sanitize_user_message(raw) {
                if !current_items.is_empty() {
                    turn_idx += 1;
                    turns.push(Turn {
                        id: format!("hist-turn-{turn_idx}"),
                        parent_turn_id: None,
                        branch_info: None,
                        status: TurnStatus::Completed,
                        started_at: val["timestamp"].as_str().unwrap_or("").to_owned(),
                        completed_at: None,
                        items: std::mem::take(&mut current_items),
                        error: None,
                    });
                }
                last_user_text = Some(text.clone());
                current_items.push(CanonicalTimelineItem::UserMessage {
                    id: format!("u-{}", turns.len() + 1),
                    text,
                    attachments: vec![],
                    browser_annotations: vec![],
                });
            }
            continue;
        }

        if rtype != "response_item" {
            continue;
        }
        match ptype {
            "message" => {
                let role = p["role"].as_str().unwrap_or("");
                let raw_text = extract_codex_content_text(&p["content"]);
                if role == "user" {
                    let Some(text) = sanitize_user_message(&raw_text) else {
                        continue;
                    };
                    if last_user_text.as_deref() == Some(text.as_str()) && current_items.len() == 1 {
                        continue;
                    }
                    if !current_items.is_empty() {
                        turn_idx += 1;
                        turns.push(Turn {
                            id: format!("hist-turn-{turn_idx}"),
                            parent_turn_id: None,
                            branch_info: None,
                            status: TurnStatus::Completed,
                            started_at: val["timestamp"].as_str().unwrap_or("").to_owned(),
                            completed_at: None,
                            items: std::mem::take(&mut current_items),
                            error: None,
                        });
                    }
                    last_user_text = Some(text.clone());
                    current_items.push(CanonicalTimelineItem::UserMessage {
                        id: format!("u-{}", turns.len() + 1),
                        text,
                        attachments: vec![],
                        browser_annotations: vec![],
                    });
                } else if role == "assistant" && !raw_text.trim().is_empty() {
                    current_items.push(CanonicalTimelineItem::AssistantMarkdown {
                        id: format!("a-{}-{}", turns.len() + 1, current_items.len()),
                        markdown: raw_text,
                    });
                }
            }
            "reasoning" => {
                let text = p["summary"]
                    .as_array()
                    .map(|arr| arr.iter().filter_map(|s| s["text"].as_str().or_else(|| s.as_str())).collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                if !text.trim().is_empty() {
                    current_items.push(CanonicalTimelineItem::Reasoning {
                        id: format!("r-{}", current_items.len()),
                        summary: String::new(),
                        content_markdown: text,
                        collapsed_by_default: true,
                    });
                }
            }
            "function_call" | "custom_tool_call" => {
                let name = p["name"].as_str().unwrap_or("tool").to_owned();
                let raw_args = &p["arguments"];
                let (tool_kind, title) = classify_generic_tool(&name, raw_args);
                let args = compact_codex_value(raw_args, 2048);
                current_items.push(CanonicalTimelineItem::ToolCall {
                    id: p["call_id"].as_str().unwrap_or("call").to_owned(),
                    tool_name: name,
                    tool_kind,
                    title,
                    args,
                    output: String::new(),
                    status: ToolCallStatus::Completed,
                    duration_ms: None,
                });
            }
            "function_call_output" | "custom_tool_call_output" => {
                let call_id = p["call_id"].as_str().unwrap_or("");
                let raw_output = p["output"].as_str().map(ToOwned::to_owned).unwrap_or_else(|| extract_codex_content_text(&p["output"]));
                let output = truncate_history_output(raw_output, 8192);
                if !call_id.is_empty() {
                    if let Some(CanonicalTimelineItem::ToolCall { output: existing_out, .. }) = current_items
                        .iter_mut()
                        .rev()
                        .find(|i| matches!(i, CanonicalTimelineItem::ToolCall { id, .. } if id == call_id))
                    {
                        *existing_out = output;
                    }
                }
            }
            _ => {}
        }
    }

    if !current_items.is_empty() {
        turn_idx += 1;
        turns.push(Turn {
            id: format!("hist-turn-{turn_idx}"),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Completed,
            started_at: now_rfc3339(),
            completed_at: None,
            items: current_items,
            error: None,
        });
    }
    Some(NativeSessionBundle {
        turns,
        context_usage: latest_usage,
        model,
        reasoning_effort: effort,
    })
}

pub fn parse_codex_rollout_turns(path: &Path) -> Option<Vec<Turn>>
{
    parse_codex_rollout_bundle(path).map(|b| b.turns)
}

/// Extracts the latest `(model, reasoning_effort)` recorded in a Codex rollout `.jsonl` (`#8`).
pub fn extract_codex_model_and_effort(path: &Path) -> (Option<String>, Option<String>)
{
    let Ok(file) = File::open(path) else {
        return (None, None);
    };
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if !(line.contains("\"turn_context\"") || line.contains("\"session_meta\"") || line.contains("\"model\"")) {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let rtype = val["type"].as_str().unwrap_or("");
        if rtype == "turn_context" || rtype == "session_meta" || rtype == "event_msg" {
            update_codex_model_effort_from_payload(&val["payload"], &mut model, &mut effort);
        }
    }
    (model, effort)
}

/// Extracts the latest reported `token_count` context usage from a Codex rollout `.jsonl` file,
/// resetting cleanly across compaction boundaries (`#3`, `#7`).
pub fn extract_codex_context_usage(path: &Path) -> Option<ThreadContextUsage>
{
    let file = File::open(path).ok()?;
    let mut latest: Option<ThreadContextUsage> = None;
    let mut last_window: Option<u64> = None;
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if !line.contains("token_count") && !line.contains("compacted") {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let rtype = val["type"].as_str().unwrap_or("");
        let ptype = val["payload"]["type"].as_str().unwrap_or("");
        if rtype == "compacted" || (rtype == "event_msg" && ptype == "context_compacted") {
            let est = val["payload"]["message"].as_str().map(|m| (m.chars().count() / 3) as u64).unwrap_or(0);
            latest = Some(ThreadContextUsage {
                used_tokens: est,
                context_window: last_window,
                input_tokens: Some(est),
                output_tokens: None,
                cached_tokens: None,
                estimated: true,
            });
            continue;
        }
        if rtype != "event_msg" || ptype != "token_count" {
            continue;
        }
        if let Some(parsed) = parse_codex_token_count_usage(&val["payload"]) {
            if parsed.context_window.is_some() {
                last_window = parsed.context_window;
            }
            latest = Some(parsed);
        }
    }
    latest
}

fn update_codex_model_effort_from_payload(p: &Value, model: &mut Option<String>, effort: &mut Option<String>)
{
    if let Some(m) = p
        .get("model")
        .or_else(|| p.pointer("/collaboration_mode/settings/model"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        *model = Some(m.to_owned());
    }
    if let Some(e) = p
        .get("effort")
        .or_else(|| p.get("reasoning_effort"))
        .or_else(|| p.pointer("/collaboration_mode/settings/reasoning_effort"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        *effort = Some(e.to_ascii_lowercase());
    }
}

fn parse_codex_token_count_usage(p: &Value) -> Option<ThreadContextUsage>
{
    let info = &p["info"];
    if info.is_null() {
        return None;
    }
    let usage = if !info["last_token_usage"].is_null() {
        &info["last_token_usage"]
    } else {
        &info["total_token_usage"]
    };
    let input = usage["input_tokens"].as_u64();
    let output = usage["output_tokens"].as_u64();
    let cached = usage["cached_input_tokens"].as_u64();
    let total = usage["total_tokens"].as_u64().or_else(|| Some(input.unwrap_or(0).saturating_add(output.unwrap_or(0))));
    let window = info["model_context_window"].as_u64();
    let used_tokens = total.filter(|&t| t > 0)?;
    Some(ThreadContextUsage {
        used_tokens,
        context_window: window,
        input_tokens: input,
        output_tokens: output,
        cached_tokens: cached,
        estimated: false,
    })
}

pub(super) fn extract_codex_content_text(content: &Value) -> String
{
    if let Some(s) = content.as_str() {
        return s.to_owned();
    }
    content
        .as_array()
        .map(|arr| arr.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn compact_codex_value(val: &Value, max_bytes: usize) -> Value
{
    let s = val.to_string();
    if s.len() <= max_bytes {
        return val.clone();
    }
    let clipped: String = s.chars().take(max_bytes.saturating_sub(32)).collect();
    Value::String(format!("{clipped}\n… [truncated]"))
}

fn truncate_history_output(out: String, max_chars: usize) -> String
{
    if out.len() <= max_chars {
        return out;
    }
    let clipped: String = out.chars().take(max_chars).collect();
    format!("{clipped}\n… [truncated]")
}
