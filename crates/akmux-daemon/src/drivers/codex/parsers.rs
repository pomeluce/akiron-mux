//! Codex app-server payload parsers for timeline items, approvals, user-input questions, and MCP elicitations.

use std::collections::HashMap;

use akmux_protocol::*;
use serde_json::{json, Value};

use crate::drivers::redact_driver_error;

pub(super) fn rpc_id_token(id: &RpcId) -> String
{
    match id {
        RpcId::Number(n) => n.to_string(),
        RpcId::String(s) => s.clone(),
    }
}

pub(super) fn format_codex_command_value(val: &Value) -> Option<String>
{
    if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(s.to_owned());
    }
    if let Some(arr) = val.as_array() {
        let joined: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
        if !joined.is_empty() {
            return Some(joined.join(" "));
        }
    }
    None
}

pub(super) fn format_codex_approval_title_and_body(method: &str, params: &Value) -> (String, String)
{
    let cmd = format_codex_command_value(&params["command"]);
    let title = match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            format!("Execute command: {}", cmd.as_deref().unwrap_or("command"))
        }
        "item/fileChange/requestApproval" | "applyPatchApproval" => "Approve file changes".to_owned(),
        "item/permissions/requestApproval" => "Approve permission escalation".to_owned(),
        _ => format!("Approval requested ({method})"),
    };
    let mut parts = Vec::new();
    if let Some(c) = cmd {
        parts.push(c);
    }
    if let Some(cwd) = params["cwd"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("cwd: {cwd}"));
    }
    if let Some(reason) = params["reason"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(reason.to_owned());
    }
    if let Some(root) = params["grantRoot"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("grantRoot: {root}"));
    }
    if let Some(changes) = params["fileChanges"].as_object() {
        if !changes.is_empty() {
            let files: Vec<&str> = changes.keys().map(String::as_str).take(8).collect();
            parts.push(files.join("\n"));
        }
    }
    if parts.is_empty() && !params["permissions"].is_null() {
        parts.push(serde_json::to_string_pretty(&params["permissions"]).unwrap_or_else(|_| params["permissions"].to_string()));
    }
    (redact_driver_error(&title), redact_driver_error(&parts.join("\n")))
}

pub(super) fn map_codex_item(raw: &Value, completed: bool) -> Option<CanonicalTimelineItem>
{
    let kind = raw["type"].as_str()?;
    let id = raw["id"].as_str().unwrap_or("item").to_owned();
    match kind {
        "reasoning" => {
            let text = raw["content"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            Some(CanonicalTimelineItem::Reasoning {
                id,
                summary: raw["summary"].as_array().and_then(|a| a.first()).and_then(Value::as_str).unwrap_or("").to_owned(),
                content_markdown: text,
                collapsed_by_default: true,
            })
        }
        "agentMessage" => {
            let text = raw["text"]
                .as_str()
                .map(ToOwned::to_owned)
                .or_else(|| {
                    raw["content"]
                        .as_array()
                        .map(|arr| arr.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(""))
                })
                .unwrap_or_default();
            Some(CanonicalTimelineItem::AssistantMarkdown { id, markdown: text })
        }
        "commandExecution" => {
            let cmd = format_codex_command_value(&raw["command"]).unwrap_or_else(|| "shell".into());
            Some(CanonicalTimelineItem::ToolCall {
                id,
                tool_name: "commandExecution".into(),
                tool_kind: ToolCallKind::Command,
                title: cmd.clone(),
                args: json!({ "command": cmd, "cwd": raw["cwd"] }),
                output: redact_driver_error(raw["aggregatedOutput"].as_str().unwrap_or("")),
                status: if completed { ToolCallStatus::Completed } else { ToolCallStatus::Running },
                duration_ms: raw["durationMs"].as_u64(),
            })
        }
        "fileChange" => {
            let paths: Vec<String> = raw["changes"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|c| c["path"].as_str().map(ToOwned::to_owned)).collect())
                .unwrap_or_default();
            let title = match paths.as_slice() {
                [] => raw["path"].as_str().unwrap_or("file changes").to_owned(),
                [single] => single.clone(),
                [first, rest @ ..] => format!("{first} (+{})", rest.len()),
            };
            let status = match raw["status"].as_str() {
                Some("failed" | "declined") => ToolCallStatus::Failed,
                Some("completed") => ToolCallStatus::Completed,
                _ if completed => ToolCallStatus::Completed,
                _ => ToolCallStatus::Running,
            };
            Some(CanonicalTimelineItem::ToolCall {
                id,
                tool_name: "fileChange".into(),
                tool_kind: ToolCallKind::FileWrite,
                title,
                args: json!({ "paths": paths }),
                output: String::new(),
                status,
                duration_ms: None,
            })
        }
        "contextCompaction" => Some(CanonicalTimelineItem::ContextCompaction {
            id,
            status: if completed { ToolCallStatus::Completed } else { ToolCallStatus::Running },
            tokens_before: None,
            tokens_after: None,
            error: None,
        }),
        _ => None,
    }
}

pub(super) fn parse_codex_user_input_questions(raw: &Value) -> Vec<UserQuestionItem>
{
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .enumerate()
        .map(|(idx, q)| {
            let id = q["id"].as_str().map(ToOwned::to_owned).unwrap_or_else(|| format!("q{}", idx + 1));
            let header = redact_driver_error(q["header"].as_str().unwrap_or(""));
            let question = redact_driver_error(q["question"].as_str().unwrap_or(""));
            let options = q["options"]
                .as_array()
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| {
                            let label = o["label"].as_str().or_else(|| o.as_str())?.trim();
                            if label.is_empty() {
                                return None;
                            }
                            Some(QuestionOption {
                                label: redact_driver_error(label),
                                description: redact_driver_error(o["description"].as_str().unwrap_or("")),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let allow_other = q["isOther"].as_bool().unwrap_or(options.is_empty());
            UserQuestionItem {
                id,
                header,
                question,
                is_multi_select: q["isMultiSelect"].as_bool().or_else(|| q["is_multi_select"].as_bool()).unwrap_or(false),
                allow_other,
                is_secret: q["isSecret"].as_bool().unwrap_or(false),
                placeholder: None,
                prefill: None,
                options,
            }
        })
        .collect()
}

pub(super) fn parse_codex_elicitation(params: &Value) -> (Vec<UserQuestionItem>, HashMap<String, String>)
{
    let mut questions = Vec::new();
    let mut field_types = HashMap::new();
    let message = redact_driver_error(params["message"].as_str().unwrap_or("Please provide input"));
    if let Some(props) = params["requestedSchema"]["properties"].as_object() {
        for (key, schema) in props {
            let ftype = schema["type"].as_str().unwrap_or("string").to_owned();
            field_types.insert(key.clone(), ftype.clone());
            let title = schema["title"].as_str().unwrap_or(key);
            let desc = schema["description"].as_str().unwrap_or("");
            let q_text = if desc.is_empty() { title.to_owned() } else { format!("{title}: {desc}") };
            let mut options = Vec::new();
            if let Some(arr) = schema["enum"].as_array() {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        options.push(QuestionOption {
                            label: s.to_owned(),
                            description: String::new(),
                        });
                    }
                }
            } else if let Some(arr) = schema["oneOf"].as_array().or_else(|| schema["items"]["oneOf"].as_array()) {
                for v in arr {
                    if let Some(c) = v["const"].as_str() {
                        options.push(QuestionOption {
                            label: c.to_owned(),
                            description: v["title"].as_str().unwrap_or("").to_owned(),
                        });
                    }
                }
            } else if ftype == "boolean" {
                options.push(QuestionOption {
                    label: "true".into(),
                    description: String::new(),
                });
                options.push(QuestionOption {
                    label: "false".into(),
                    description: String::new(),
                });
            }
            questions.push(UserQuestionItem {
                id: key.clone(),
                header: title.to_owned(),
                question: redact_driver_error(&q_text),
                is_multi_select: ftype == "array",
                allow_other: options.is_empty(),
                is_secret: false,
                placeholder: None,
                prefill: schema["default"].as_str().map(ToOwned::to_owned),
                options,
            });
        }
    }
    if questions.is_empty() {
        questions.push(UserQuestionItem {
            id: "confirm".into(),
            header: "MCP".into(),
            question: message,
            options: vec![
                QuestionOption {
                    label: "Accept".into(),
                    description: String::new(),
                },
                QuestionOption {
                    label: "Decline".into(),
                    description: String::new(),
                },
            ],
            is_multi_select: false,
            allow_other: false,
            is_secret: false,
            placeholder: None,
            prefill: None,
        });
    }
    (questions, field_types)
}

pub(super) fn build_codex_elicitation_response(response: QuestionResponse, field_types: &HashMap<String, String>) -> Value
{
    if response.cancelled {
        return json!({ "action": "cancel", "content": Value::Null, "_meta": Value::Null });
    }
    let mut content = serde_json::Map::new();
    for entry in response.answers {
        let kind = field_types.get(&entry.question_id).map(String::as_str).unwrap_or("string");
        let val = match kind {
            "array" => json!(entry.answers),
            "boolean" => {
                let first = entry.answers.first().map(String::as_str).unwrap_or("");
                json!(matches!(first.to_ascii_lowercase().as_str(), "true" | "yes" | "allow" | "是" | "确认"))
            }
            "number" | "integer" => entry
                .answers
                .first()
                .and_then(|s| s.parse::<f64>().ok())
                .map(|n| json!(n))
                .unwrap_or_else(|| json!(entry.answers.first().cloned().unwrap_or_default())),
            _ => json!(entry.answers.first().cloned().unwrap_or_default()),
        };
        content.insert(entry.question_id, val);
    }
    json!({ "action": "accept", "content": Value::Object(content), "_meta": Value::Null })
}
