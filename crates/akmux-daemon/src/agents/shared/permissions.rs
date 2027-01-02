//! Shared real-time 4-tier approval permission evaluator (`Plan` / `Ask` / `AutoEdit` / `FullAccess`).
//!
//! Reusable across Antigravity ACP and any future callback-approval Agent adapter (`ADR-0001`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use akmux_protocol::{ApprovalOption, ApprovalOptionKind, ApprovalPermissionMode, RpcId};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::drivers::DriverEvent;

#[derive(Clone, Debug)]
pub struct PendingPermissionEntry
{
    pub rpc_id: RpcId,
    pub tool_call_id: Option<String>,
    pub tool_name: String,
    pub tool_kind: String,
    pub command_line: String,
    pub options: Vec<ApprovalOption>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivePermissionDecision
{
    PromptUser,
    AutoAllow(String),
    AutoDeny(String),
}

/// Parses an initial `DriverStartRequest::approval_policy` token into a live `ApprovalPermissionMode`.
pub fn parse_permission_mode(raw: Option<&str>) -> ApprovalPermissionMode
{
    match raw.map(str::trim) {
        Some("plan") => ApprovalPermissionMode::Plan,
        Some("ask" | "default") => ApprovalPermissionMode::Ask,
        Some("full-access" | "never") => ApprovalPermissionMode::FullAccess,
        Some("auto-edit" | "accept-edits" | "auto" | "on-request") | None => ApprovalPermissionMode::AutoEdit,
        _ => ApprovalPermissionMode::AutoEdit,
    }
}

/// Evaluates whether a pending tool/command permission request should be auto-allowed,
/// auto-denied, or prompted to the user under `mode`.
pub fn evaluate_live_permission(mode: ApprovalPermissionMode, tool_name: &str, tool_kind: &str, command_line: &str, options: &[ApprovalOption]) -> LivePermissionDecision
{
    match mode {
        ApprovalPermissionMode::Ask => LivePermissionDecision::PromptUser,
        ApprovalPermissionMode::FullAccess => LivePermissionDecision::AutoAllow(pick_allow_option_id(options)),
        ApprovalPermissionMode::Plan => {
            if is_readonly_tool(tool_name, tool_kind) {
                LivePermissionDecision::AutoAllow(pick_allow_option_id(options))
            } else {
                LivePermissionDecision::AutoDeny(pick_deny_option_id(options))
            }
        }
        ApprovalPermissionMode::AutoEdit => {
            if is_readonly_tool(tool_name, tool_kind)
                || is_workspace_edit_tool(tool_name, tool_kind)
                || (is_command_tool(tool_name, tool_kind) && is_safe_non_destructive_command(command_line))
            {
                LivePermissionDecision::AutoAllow(pick_allow_option_id(options))
            } else {
                LivePermissionDecision::PromptUser
            }
        }
    }
}

/// Drains and immediately resolves any already-pending ACP permission requests that are
/// now auto-allowed or auto-denied under `mode`, emitting `DriverEvent::ApprovalResolved`.
pub fn resolve_pending_acp_approvals_for_mode(
    mode: ApprovalPermissionMode,
    approvals: &Arc<Mutex<HashMap<String, PendingPermissionEntry>>>,
    auto_reply_tx: &mpsc::UnboundedSender<(RpcId, Value)>,
    events: &mpsc::UnboundedSender<DriverEvent>,
)
{
    let auto_resolved: Vec<(String, PendingPermissionEntry, String)> = approvals
        .lock()
        .map(|mut map| {
            let mut matched = Vec::new();
            let keys: Vec<String> = map.keys().cloned().collect();
            for aid in keys {
                let decision = map
                    .get(&aid)
                    .map(|p| evaluate_live_permission(mode, &p.tool_name, &p.tool_kind, &p.command_line, &p.options));
                if let Some(LivePermissionDecision::AutoAllow(opt) | LivePermissionDecision::AutoDeny(opt)) = decision {
                    if let Some(entry) = map.remove(&aid) {
                        matched.push((aid, entry, opt));
                    }
                }
            }
            matched
        })
        .unwrap_or_default();
    for (aid, entry, opt_id) in auto_resolved {
        let _ = auto_reply_tx.send((entry.rpc_id, json!({ "outcome": { "outcome": "selected", "optionId": opt_id } })));
        let _ = events.send(DriverEvent::ApprovalResolved {
            approval_id: aid,
            option_id: Some(opt_id),
        });
    }
}

pub fn pick_allow_option_id(options: &[ApprovalOption]) -> String
{
    options
        .iter()
        .find(|o| o.kind == ApprovalOptionKind::AllowOnce)
        .or_else(|| options.iter().find(|o| o.kind == ApprovalOptionKind::AllowAlways))
        .or_else(|| options.iter().find(|o| o.option_id.to_ascii_lowercase().contains("allow")))
        .map(|o| o.option_id.clone())
        .unwrap_or_else(|| "allow".into())
}

pub fn pick_deny_option_id(options: &[ApprovalOption]) -> String
{
    options
        .iter()
        .find(|o| o.kind == ApprovalOptionKind::DenyOnce)
        .or_else(|| options.iter().find(|o| o.kind == ApprovalOptionKind::DenyAlways))
        .or_else(|| {
            options
                .iter()
                .find(|o| o.option_id.to_ascii_lowercase().contains("deny") || o.option_id.to_ascii_lowercase().contains("reject"))
        })
        .map(|o| o.option_id.clone())
        .unwrap_or_else(|| "deny".into())
}

fn is_readonly_tool(tool_name: &str, tool_kind: &str) -> bool
{
    let k = tool_kind.to_ascii_lowercase();
    let n = tool_name.to_ascii_lowercase();
    matches!(k.as_str(), "read" | "search") || matches!(n.as_str(), "read_file" | "list_dir" | "grep_search" | "find_by_name" | "view_file" | "glob" | "grep")
}

fn is_workspace_edit_tool(tool_name: &str, tool_kind: &str) -> bool
{
    let k = tool_kind.to_ascii_lowercase();
    let n = tool_name.to_ascii_lowercase();
    k == "edit"
        || matches!(
            n.as_str(),
            "write_file" | "edit_file" | "apply_patch" | "replace_file_content" | "multi_replace_file_content"
        )
}

fn is_command_tool(tool_name: &str, tool_kind: &str) -> bool
{
    let k = tool_kind.to_ascii_lowercase();
    let n = tool_name.to_ascii_lowercase();
    k == "execute" || matches!(n.as_str(), "run_command" | "bash" | "shell" | "exec" | "commandexecution")
}

/// Conservative classifier for `AutoEdit`: auto-approves benign read/build/test commands while
/// prompting before destructive, privileged, or shell-piped execution commands.
pub fn is_safe_non_destructive_command(cmd: &str) -> bool
{
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let risky_substrings = [
        "rm ",
        "rm\t",
        "rmdir ",
        "sudo ",
        "su ",
        "doas ",
        "chmod ",
        "chown ",
        "chgrp ",
        "mkfs",
        "dd ",
        "fdisk",
        "parted",
        "shutdown",
        "reboot",
        "kill ",
        "pkill ",
        "killall ",
        "git push",
        "git reset --hard",
        "git clean",
        "git checkout --",
        "git branch -d",
        "git rebase",
        "docker rm",
        "docker rmi",
        "docker system prune",
        "kubectl delete",
        "kubectl apply",
        "npm publish",
        "cargo publish",
        "| sh",
        "| bash",
        "| zsh",
        "eval ",
        " > /",
        " >> /",
    ];
    if risky_substrings.iter().any(|bad| lower.contains(bad)) {
        return false;
    }
    let mut saw_segment = false;
    for raw_seg in trimmed.split([';', '|', '&', '\n']) {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        saw_segment = true;
        let first_cmd = seg
            .split_whitespace()
            .find(|tok| !tok.contains('=') || tok.starts_with('-'))
            .unwrap_or("")
            .trim_matches(['(', ')', '"', '\''])
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let ok = matches!(
            first_cmd.as_str(),
            "echo"
                | "printf"
                | "pwd"
                | "ls"
                | "ll"
                | "la"
                | "cat"
                | "head"
                | "tail"
                | "wc"
                | "rg"
                | "grep"
                | "find"
                | "fd"
                | "tree"
                | "stat"
                | "file"
                | "which"
                | "whoami"
                | "uname"
                | "date"
                | "env"
                | "git"
                | "cargo"
                | "rustc"
                | "rustfmt"
                | "pnpm"
                | "npm"
                | "yarn"
                | "bun"
                | "node"
                | "npx"
                | "tsc"
                | "jest"
                | "vitest"
                | "pytest"
                | "go"
                | "make"
                | "cmake"
                | "nix"
                | "sed"
                | "awk"
                | "sort"
                | "uniq"
                | "cut"
                | "tr"
                | "jq"
                | "diff"
                | "true"
                | "false"
        );
        if !ok {
            return false;
        }
    }
    saw_segment
}
