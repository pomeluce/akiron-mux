//! Host-local discovery of per-Agent available models, thinking levels, and slash commands
//! (`docs/desktop-ui-spec.md` `CP-03`, `CP-09`, `PI-04`).

mod antigravity;
mod antigravity_match;
mod antigravity_parse;
mod codex;
mod pi;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use akmux_protocol::*;

pub use antigravity::{read_agy_global_model_config, resolve_agy_native_model_id, warm_agy_models_cache, write_agy_global_model_config};
pub use antigravity_match::match_agy_model_ref;
#[cfg(test)]
pub(crate) use antigravity_parse::parse_agy_models_output;

/// Lists available models + supported thinking levels for one Agent on this Host.
pub fn list_agent_models(agent: AgentKind, home_dir: &Path, snapshots: &[AgentProviderSnapshot]) -> Vec<AgentModelInfo>
{
    match agent {
        AgentKind::Codex => codex::discover_codex_models(home_dir, snapshots),
        AgentKind::Antigravity => antigravity::discover_antigravity_models(home_dir),
        AgentKind::Pi => pi::discover_pi_models(home_dir, snapshots),
    }
}

/// Lists all discoverable `/` commands for the active Agent + enabled skills + workspace shortcuts.
pub fn list_slash_commands(agent: AgentKind, enabled_skills: &[SkillEntryDto], home_dir: &Path, cwd: Option<&Path>) -> Vec<SlashCommandInfo>
{
    let mut cmds = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |cmd: SlashCommandInfo| {
        if seen.insert(cmd.name.clone()) {
            cmds.push(cmd);
        }
    };

    // 1. Agent built-in commands
    match agent {
        AgentKind::Codex => {
            for (name, desc, hint) in [
                ("new", "Start a fresh conversation", None),
                ("compact", "Summarize conversation context to save tokens", Some("[instructions]")),
                ("rename", "Rename current conversation", Some("<name>")),
                ("fork", "Branch conversation from the current point", None),
                ("plan", "Switch into structured planning mode", Some("<goal>")),
                ("review", "Run code review on current changes", None),
                ("model", "Switch active Codex model", Some("[model]")),
                ("clear", "Clear pending input queue", None),
            ] {
                push(SlashCommandInfo {
                    name: name.into(),
                    description: desc.into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(AgentKind::Codex),
                    argument_hint: hint.map(ToOwned::to_owned),
                });
            }
        }
        AgentKind::Antigravity => {
            for (name, desc, hint) in [
                ("new", "Start a new Antigravity conversation", None),
                ("compact", "Compact conversation history", None),
                ("rename", "Rename current conversation", Some("<name>")),
                ("plan", "Create a step-by-step plan before execution", Some("<task>")),
                ("grill-me", "Align on design choices through interactive Q&A", Some("<topic>")),
                ("goal", "Run a thorough autonomous goal loop", Some("<goal>")),
                ("boost", "Deep multi-perspective planning and verification", Some("<task>")),
                ("learn", "Capture a reusable rule or skill", None),
            ] {
                push(SlashCommandInfo {
                    name: name.into(),
                    description: desc.into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(AgentKind::Antigravity),
                    argument_hint: hint.map(ToOwned::to_owned),
                });
            }
        }
        AgentKind::Pi => {
            for (name, desc, hint) in [
                ("new", "Start a fresh Pi session", None),
                ("compact", "Compact conversation context", Some("[instructions]")),
                ("fork", "Fork a new Pi session from an earlier message", None),
                ("clone", "Duplicate current active session branch", None),
                ("rename", "Set Pi session display name", Some("<name>")),
                ("name", "Set Pi session display name", Some("<name>")),
                ("model", "Switch Pi provider/model", Some("<provider/model>")),
                ("thinking", "Set Pi thinking level", Some("<off|low|medium|high|xhigh|max>")),
                ("reload", "Reload Pi extensions, skills, and prompt templates", None),
            ] {
                push(SlashCommandInfo {
                    name: name.into(),
                    description: desc.into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(AgentKind::Pi),
                    argument_hint: hint.map(ToOwned::to_owned),
                });
            }
        }
    }

    // 2. Enabled Skills for this Agent
    for skill in enabled_skills {
        if !skill.enabled_for_agents.contains(&agent) {
            continue;
        }
        let cmd_name = match agent {
            AgentKind::Pi => format!("skill:{}", skill.name),
            AgentKind::Codex | AgentKind::Antigravity => skill.name.clone(),
        };
        push(SlashCommandInfo {
            name: cmd_name,
            description: if skill.description.is_empty() {
                format!("Run skill `{}`", skill.name)
            } else {
                skill.description.clone()
            },
            source: SlashCommandSource::Skill,
            agent: Some(agent),
            argument_hint: Some("[task]".into()),
        });
    }

    // 3. Prompt templates / extensions discovered from CLI directories
    if agent == AgentKind::Pi {
        let mut prompt_dirs = vec![home_dir.join(".pi/agent/prompts")];
        if let Some(c) = cwd {
            prompt_dirs.push(c.join(".pi/agent/prompts"));
        }
        for dir in prompt_dirs {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("md") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            push(SlashCommandInfo {
                                name: stem.to_owned(),
                                description: format!("Pi prompt template ({})", path.file_name().and_then(|n| n.to_str()).unwrap_or(stem)),
                                source: SlashCommandSource::PromptTemplate,
                                agent: Some(AgentKind::Pi),
                                argument_hint: Some("[args]".into()),
                            });
                        }
                    }
                }
            }
        }
    }

    // 4. AkironMux Workspace shortcuts
    for (name, desc, hint) in [
        ("files", "Open Workspace File Explorer panel", None),
        ("diff", "Open Git Diff & Review panel", None),
        ("browser", "Open Built-in Browser panel", Some("[url]")),
        ("terminal", "Open Built-in Terminal panel", None),
        ("side", "Open Side Chat panel", None),
        ("schedule", "Attach or manage a Scheduled Task on this thread", None),
    ] {
        push(SlashCommandInfo {
            name: name.into(),
            description: desc.into(),
            source: SlashCommandSource::Workspace,
            agent: None,
            argument_hint: hint.map(ToOwned::to_owned),
        });
    }

    cmds
}

pub(super) fn tier_sort_rank(tier: &str) -> usize
{
    match tier {
        "off" => 0,
        "minimal" => 1,
        "low" => 2,
        "medium" => 3,
        "high" => 4,
        "xhigh" => 5,
        "max" => 6,
        "ultra" => 7,
        "persistent" => 8,
        _ => 99,
    }
}
