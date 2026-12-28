//! Headless Multi-Trigger Composer Parser & Matcher (`D4`, `CP-03`, `CP-04`):
//! - `/` Slash Commands (Agent built-ins localized, enabled Skills, Workspace shortcuts, Prompt Templates)
//! - `@` Context Mentions (Workspace files, `@git:diff`, `@git:staged`, `@browser:page`, `@browser:errors`, `@skill:<name>`)
//! - `$` Dedicated Skill Trigger (Codex / Orca style `$skill-name` at word boundary)
//! - `#` Reference Trigger (cross-reference another Thread or Prompt Template)

mod fuzzy;

use akmux_protocol::*;

pub use fuzzy::fuzzy_match_score;

use crate::i18n::{self, Language};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveTrigger
{
    Slash
    {
        start_byte: usize, query: String
    },
    Mention
    {
        start_byte: usize, query: String
    },
    Skill
    {
        start_byte: usize, query: String
    },
    Reference
    {
        start_byte: usize, query: String
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerMentionKind
{
    WorkspaceFile(String),
    GitDiff,
    GitStaged,
    BrowserPage,
    BrowserErrors,
    Skill(String),
    ThreadRef
    {
        thread_id: String,
        title: String,
    },
    PromptTemplate(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerMentionChip
{
    pub id: String,
    pub label: String,
    pub kind: ComposerMentionKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate
{
    pub label: String,
    pub subtitle: String,
    pub kind: ComposerMentionKind,
}

/// Detects an active `/`, `@`, `$`, or `#` trigger token at the end of the composer input.
pub fn detect_active_trigger(text: &str) -> Option<ActiveTrigger>
{
    if text.is_empty() {
        return None;
    }
    let last_ws = text.rfind(|c: char| c.is_whitespace());
    let token_start = last_ws.map(|idx| idx + text[idx..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0);
    let token = &text[token_start..];
    if let Some(rest) = token.strip_prefix('/') {
        let at_line_start = token_start == 0 || text[..token_start].ends_with('\n') || text[..token_start].ends_with(' ');
        if at_line_start && !rest.contains('/') {
            return Some(ActiveTrigger::Slash {
                start_byte: token_start,
                query: rest.to_owned(),
            });
        }
    }
    if let Some(rest) = token.strip_prefix('@') {
        return Some(ActiveTrigger::Mention {
            start_byte: token_start,
            query: rest.to_owned(),
        });
    }
    if let Some(rest) = token.strip_prefix('$') {
        if !rest.contains('/') {
            return Some(ActiveTrigger::Skill {
                start_byte: token_start,
                query: rest.to_owned(),
            });
        }
    }
    if let Some(rest) = token.strip_prefix('#') {
        if !rest.starts_with('#') {
            return Some(ActiveTrigger::Reference {
                start_byte: token_start,
                query: rest.to_owned(),
            });
        }
    }
    None
}

/// Detects an active `/`, `@`, `$`, or `#` trigger token immediately before `cursor_byte`.
pub fn detect_active_trigger_at(text: &str, cursor_byte: usize) -> Option<(ActiveTrigger, usize)>
{
    let end = cursor_byte.min(text.len());
    if end == 0 || !text.is_char_boundary(end) {
        return None;
    }
    let before = &text[..end];
    let trig = detect_active_trigger(before)?;
    Some((trig, end))
}

pub fn filter_slash_commands<'a>(commands: &'a [SlashCommandInfo], query: &str, lang: Language) -> Vec<&'a SlashCommandInfo>
{
    let mut scored: Vec<(i32, &'a SlashCommandInfo)> = commands
        .iter()
        .filter_map(|cmd| {
            let disp = i18n::slash_command_display_name(lang, cmd);
            let desc_loc = i18n::slash_command_description(lang, cmd);
            let bare_name = cmd.name.strip_prefix("skill:").unwrap_or(&cmd.name);
            let primary = [fuzzy_match_score(&cmd.name, query), fuzzy_match_score(bare_name, query), fuzzy_match_score(&disp, query)]
                .into_iter()
                .flatten()
                .max();
            let secondary = [fuzzy_match_score(&desc_loc, query), fuzzy_match_score(&cmd.description, query)]
                .into_iter()
                .flatten()
                .max()
                .map(|s| (s / 3).min(220));
            let score = primary.into_iter().chain(secondary).max()?;
            Some((score, cmd))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(16).map(|(_, c)| c).collect()
}

pub fn build_mention_candidates(files: &[WorkspaceDirEntry], skills: &[SkillEntryDto], active_agent: AgentKind, query: &str, lang: Language) -> Vec<MentionCandidate>
{
    let mut scored: Vec<(i32, MentionCandidate)> = Vec::new();

    let builtins = match lang {
        Language::ZhCn => [
            ("@git:diff", "当前工作区未提交的 Git 改动", ComposerMentionKind::GitDiff),
            ("@git:staged", "当前已暂存的 Git 变更", ComposerMentionKind::GitStaged),
            ("@browser:page", "内置浏览器当前页面地址与快照", ComposerMentionKind::BrowserPage),
            ("@browser:errors", "内置浏览器控制台与网络报错", ComposerMentionKind::BrowserErrors),
        ],
        Language::English => [
            ("@git:diff", "Uncommitted workspace Git diff", ComposerMentionKind::GitDiff),
            ("@git:staged", "Currently staged Git changes", ComposerMentionKind::GitStaged),
            ("@browser:page", "Current Built-in Browser URL & snapshot", ComposerMentionKind::BrowserPage),
            ("@browser:errors", "Current Browser Console & Network errors", ComposerMentionKind::BrowserErrors),
        ],
    };

    for (label, subtitle, kind) in builtins {
        let score = fuzzy_match_score(label.trim_start_matches('@'), query).or_else(|| fuzzy_match_score(subtitle, query).map(|s| s / 3));
        if let Some(sc) = score {
            scored.push((
                sc + 40,
                MentionCandidate {
                    label: label.into(),
                    subtitle: subtitle.into(),
                    kind,
                },
            ));
        }
    }

    for sk in skills {
        if !sk.enabled_for_agents.contains(&active_agent) {
            continue;
        }
        let label = format!("@skill:{}", sk.name);
        let score = fuzzy_match_score(&sk.name, query)
            .or_else(|| fuzzy_match_score(label.trim_start_matches('@'), query))
            .or_else(|| fuzzy_match_score(&sk.description, query).map(|s| (s / 3).min(200)));
        if let Some(sc) = score {
            scored.push((
                sc + 20,
                MentionCandidate {
                    label,
                    subtitle: if sk.description.is_empty() { sk.path.clone() } else { sk.description.clone() },
                    kind: ComposerMentionKind::Skill(sk.name.clone()),
                },
            ));
        }
    }

    for f in files {
        if f.is_dir {
            continue;
        }
        if let Some(sc) = fuzzy_match_score(&f.rel_path, query) {
            scored.push((
                sc,
                MentionCandidate {
                    label: format!("@{}", f.rel_path),
                    subtitle: format!("{} B", f.size_bytes),
                    kind: ComposerMentionKind::WorkspaceFile(f.rel_path.clone()),
                },
            ));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.cmp(&b.1.label)));
    scored.into_iter().take(16).map(|(_, c)| c).collect()
}

/// Builds `$` skill candidates strictly for skills enabled for the active Agent (`D4`).
pub fn build_skill_trigger_candidates<'a>(skills: &'a [SkillEntryDto], active_agent: AgentKind, query: &str) -> Vec<&'a SkillEntryDto>
{
    let mut scored: Vec<(i32, &'a SkillEntryDto)> = skills
        .iter()
        .filter(|sk| sk.enabled_for_agents.contains(&active_agent))
        .filter_map(|sk| {
            let primary = fuzzy_match_score(&sk.name, query);
            let secondary = fuzzy_match_score(&sk.description, query).map(|s| (s / 3).min(220));
            let score = primary.into_iter().chain(secondary).max()?;
            Some((score, sk))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(16).map(|(_, s)| s).collect()
}

/// Builds `#` reference candidates across recent Threads (of enabled Agents) and Prompt Templates (`D4`).
pub fn build_reference_candidates(
    threads: &[ThreadSummary],
    slash_commands: &[SlashCommandInfo],
    enabled_agents: &[AgentKind],
    active_thread_id: Option<&str>,
    query: &str,
) -> Vec<MentionCandidate>
{
    let mut scored: Vec<(i32, MentionCandidate)> = Vec::new();

    for cmd in slash_commands {
        if cmd.source != SlashCommandSource::PromptTemplate {
            continue;
        }
        let label = format!("#prompt:{}", cmd.name);
        let score = fuzzy_match_score(&cmd.name, query)
            .or_else(|| fuzzy_match_score(label.trim_start_matches('#'), query))
            .or_else(|| fuzzy_match_score(&cmd.description, query).map(|s| (s / 3).min(200)));
        if let Some(sc) = score {
            scored.push((
                sc + 20,
                MentionCandidate {
                    label,
                    subtitle: cmd.description.clone(),
                    kind: ComposerMentionKind::PromptTemplate(cmd.name.clone()),
                },
            ));
        }
    }

    for t in threads {
        if !enabled_agents.contains(&t.agent) || active_thread_id == Some(t.id.as_str()) {
            continue;
        }
        let score = fuzzy_match_score(&t.title, query).or_else(|| fuzzy_match_score(t.agent.display_name(), query).map(|s| s / 2));
        if let Some(sc) = score {
            scored.push((
                sc,
                MentionCandidate {
                    label: format!("#{}", t.title),
                    subtitle: format!("{} · {}", t.agent.display_name(), t.cwd),
                    kind: ComposerMentionKind::ThreadRef {
                        thread_id: t.id.clone(),
                        title: t.title.clone(),
                    },
                },
            ));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.cmp(&b.1.label)));
    scored.into_iter().take(14).map(|(_, c)| c).collect()
}

pub fn replace_trigger_token(text: &str, start_byte: usize, replacement: &str) -> String
{
    let prefix = if start_byte <= text.len() && text.is_char_boundary(start_byte) {
        &text[..start_byte]
    } else {
        text
    };
    format!("{prefix}{replacement}")
}

/// Formats structured `@`/`$`/`#` mention chips into a clean prompt preamble for the Agent.
pub fn assemble_prompt_with_mentions(text: &str, mentions: &[ComposerMentionChip], diff_patch: &str, browser_url: Option<&str>, browser_errors: &[String]) -> String
{
    if mentions.is_empty() {
        return text.to_owned();
    }
    let mut ctx_lines = Vec::new();
    for m in mentions {
        match &m.kind {
            ComposerMentionKind::WorkspaceFile(rel) => ctx_lines.push(format!("[Context File: {rel}]")),
            ComposerMentionKind::GitDiff => {
                if diff_patch.trim().is_empty() {
                    ctx_lines.push("[Context Git Diff: working tree clean]".into());
                } else {
                    let clip: String = diff_patch.chars().take(4000).collect();
                    ctx_lines.push(format!("[Context Git Diff]\n```diff\n{clip}\n```"));
                }
            }
            ComposerMentionKind::GitStaged => ctx_lines.push("[Context Git Staged Changes]".into()),
            ComposerMentionKind::BrowserPage => {
                ctx_lines.push(format!("[Context Browser Page: {}]", browser_url.unwrap_or("about:blank")));
            }
            ComposerMentionKind::BrowserErrors => {
                if browser_errors.is_empty() {
                    ctx_lines.push("[Context Browser Errors: none]".into());
                } else {
                    ctx_lines.push(format!("[Context Browser Errors]\n{}", browser_errors.join("\n")));
                }
            }
            ComposerMentionKind::Skill(name) => ctx_lines.push(format!("[Use Skill: {name}]")),
            ComposerMentionKind::ThreadRef { thread_id, title } => {
                ctx_lines.push(format!("[Reference Thread: {title} ({thread_id})]"));
            }
            ComposerMentionKind::PromptTemplate(name) => ctx_lines.push(format!("[Prompt Template: {name}]")),
        }
    }
    format!("{}\n\n{}", ctx_lines.join("\n"), text)
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn detects_slash_at_dollar_and_hash_triggers_and_replaces_tokens_cleanly()
    {
        assert_eq!(
            detect_active_trigger("/comp"),
            Some(ActiveTrigger::Slash {
                start_byte: 0,
                query: "comp".into()
            })
        );
        assert_eq!(
            detect_active_trigger("Please review @src/ui"),
            Some(ActiveTrigger::Mention {
                start_byte: 14,
                query: "src/ui".into()
            })
        );
        assert_eq!(
            detect_active_trigger("Use $tdd"),
            Some(ActiveTrigger::Skill {
                start_byte: 4,
                query: "tdd".into()
            })
        );
        assert_eq!(
            detect_active_trigger("Compare with #arch"),
            Some(ActiveTrigger::Reference {
                start_byte: 13,
                query: "arch".into()
            })
        );
        // Markdown heading `##` and path with inner slash must not trigger
        assert_eq!(detect_active_trigger("## Heading"), None);
        assert_eq!(detect_active_trigger("/usr/bin"), None);
        assert_eq!(replace_trigger_token("Check @mod", 6, ""), "Check ");
    }

    #[test]
    fn filters_slash_commands_with_localized_desc_and_assembles_mentions()
    {
        let cmds = vec![
            SlashCommandInfo {
                name: "compact".into(),
                description: "Compact context".into(),
                source: SlashCommandSource::AgentBuiltin,
                agent: Some(AgentKind::Codex),
                argument_hint: None,
            },
            SlashCommandInfo {
                name: "skill:tdd".into(),
                description: "Test driven".into(),
                source: SlashCommandSource::Skill,
                agent: Some(AgentKind::Pi),
                argument_hint: None,
            },
        ];
        assert_eq!(filter_slash_commands(&cmds, "压缩", Language::ZhCn).len(), 1);
        assert_eq!(filter_slash_commands(&cmds, "tdd", Language::ZhCn).len(), 1);
        let assembled = assemble_prompt_with_mentions(
            "Explain this",
            &[ComposerMentionChip {
                id: "c1".into(),
                label: "@src/lib.rs".into(),
                kind: ComposerMentionKind::WorkspaceFile("src/lib.rs".into()),
            }],
            "",
            None,
            &[],
        );
        assert!(assembled.contains("[Context File: src/lib.rs]"));
        assert!(assembled.ends_with("Explain this"));
    }

    #[test]
    fn fuzzy_matcher_handles_tokenized_and_subsequence_skill_queries()
    {
        assert!(fuzzy_match_score("grill-with-docs", "grildocs").is_some());
        assert!(fuzzy_match_score("grill-with-docs", "gwd").is_some());
        assert!(fuzzy_match_score("grill-with-docs", "grill docs").is_some());
        assert!(fuzzy_match_score("grill-with-docs", "xyz").is_none());
        let exact = fuzzy_match_score("grilling", "grilling").unwrap();
        let fuzzy = fuzzy_match_score("grill-with-docs", "grildocs").unwrap();
        assert!(exact > fuzzy);

        let skills = vec![
            SkillEntryDto {
                id: "1".into(),
                name: "grill-with-docs".into(),
                description: "Grill with docs".into(),
                path: "/tmp/a".into(),
                scope: SkillScope::SharedGlobal,
                read_only: false,
                owner_agent: None,
                enabled_for_agents: vec![AgentKind::Antigravity],
                validation_warnings: vec![],
            },
            SkillEntryDto {
                id: "2".into(),
                name: "tdd".into(),
                description: "Test driven".into(),
                path: "/tmp/b".into(),
                scope: SkillScope::SharedGlobal,
                read_only: false,
                owner_agent: None,
                enabled_for_agents: vec![AgentKind::Antigravity],
                validation_warnings: vec![],
            },
        ];
        let hits = build_skill_trigger_candidates(&skills, AgentKind::Antigravity, "grildocs");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "grill-with-docs");
    }
}
