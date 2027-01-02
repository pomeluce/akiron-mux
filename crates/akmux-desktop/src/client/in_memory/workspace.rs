//! Workspace, Git, Models, Slash Commands, Skills, Settings, and Terminal handlers for `InMemoryHostAdapter`.

use akmux_protocol::*;

use super::browser_plugins::handle_browser_and_plugin_request;
use super::seed::{seeded_agent_models, InMemoryHostData};

pub(super) fn handle_workspace_request(data: &mut InMemoryHostData, now: String, request: RpcRequest) -> Result<RpcResponse, RpcError>
{
    match request {
        RpcRequest::BrowseHostDirectories(BrowseHostDirectoriesParams { path, .. }) | RpcRequest::BrowseHostFiles(BrowseHostFilesParams { path, .. }) => {
            let cur = path.unwrap_or_else(|| "/home/user".into());
            Ok(RpcResponse::HostDirectoryListing {
                current_path: cur.clone(),
                parent_path: Some("/home".into()),
                entries: vec![
                    HostDirEntry {
                        name: "akmux".into(),
                        path: format!("{}/akmux", cur.trim_end_matches('/')),
                        is_dir: true,
                        is_git_repo: true,
                        size_bytes: 0,
                    },
                    HostDirEntry {
                        name: "notes".into(),
                        path: format!("{}/notes", cur.trim_end_matches('/')),
                        is_dir: true,
                        is_git_repo: false,
                        size_bytes: 0,
                    },
                ],
            })
        }
        RpcRequest::ListGitCommits(_) => Ok(RpcResponse::GitCommits(vec![GitCommitInfo {
            sha: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2".into(),
            short_sha: "a1b2c3d".into(),
            subject: "feat: initial workspace setup".into(),
            author: "Developer".into(),
            committed_at: now,
        }])),
        RpcRequest::GetGitDiff(params) => {
            if params.scope == GitDiffScope::LastTurn && params.turn_id.as_deref() == Some("turn-missing") {
                return Ok(RpcResponse::GitDiff {
                    patch_unified: String::new(),
                    files_changed: 0,
                    additions: 0,
                    deletions: 0,
                    files: Vec::new(),
                });
            }
            Ok(RpcResponse::GitDiff {
                patch_unified: "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,3 @@\n pub fn ok() {}\n+// reviewed\n".into(),
                files_changed: 1,
                additions: 1,
                deletions: 0,
                files: vec![GitDiffFileSummary {
                    path: "src/lib.rs".into(),
                    additions: 1,
                    deletions: 0,
                    status: "M".into(),
                    staged: false,
                }],
            })
        }
        RpcRequest::GitStageFile(_) | RpcRequest::GitUnstageFile(_) | RpcRequest::GitStageAll { .. } => Ok(RpcResponse::Ok),
        RpcRequest::UndoTurnEdits(_) => Ok(RpcResponse::TurnUndoResult {
            restored_files: vec!["src/lib.rs".into()],
            removed_files: vec![],
        }),
        RpcRequest::ListAllWorktrees => Ok(RpcResponse::Worktrees(vec![])),
        RpcRequest::ListAgentModels { agent } => {
            if !data.info.enabled_agents.contains(&agent) {
                return Ok(RpcResponse::AgentModels(vec![]));
            }
            Ok(RpcResponse::AgentModels(seeded_agent_models(agent)))
        }
        RpcRequest::GetAntigravityModelConfig => Ok(RpcResponse::AntigravityModelConfig(AntigravityGlobalModelConfig {
            model: Some("gemini-4-neon".into()),
            reasoning_effort: Some("high".into()),
            native_model: Some("gemini-4-neon-high".into()),
            orchestrator: Some(AntigravityOrchestratorConfig {
                planner: "gemini-4-neon-high".into(),
                executor: "gemini-4-neon-medium".into(),
            }),
        })),
        RpcRequest::SetAntigravityModelConfig(SetAntigravityModelConfigParams {
            model,
            reasoning_effort,
            orchestrator_planner,
            orchestrator_executor,
        }) => {
            for t in &mut data.threads {
                if t.summary.agent == AgentKind::Antigravity {
                    t.model = Some(model.clone());
                    t.reasoning_effort = reasoning_effort.clone();
                }
            }
            Ok(RpcResponse::AntigravityModelConfig(AntigravityGlobalModelConfig {
                model: Some(model),
                reasoning_effort,
                native_model: None,
                orchestrator: Some(AntigravityOrchestratorConfig {
                    planner: orchestrator_planner.unwrap_or_else(|| "gemini-4-neon-high".into()),
                    executor: orchestrator_executor.unwrap_or_else(|| "gemini-4-neon-medium".into()),
                }),
            }))
        }
        RpcRequest::ListSlashCommands(ListSlashCommandsParams { agent, .. }) => {
            let mut cmds = vec![
                SlashCommandInfo {
                    name: "new".into(),
                    description: "Start a fresh thread".into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(agent),
                    argument_hint: None,
                },
                SlashCommandInfo {
                    name: "compact".into(),
                    description: "Compact conversation context".into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(agent),
                    argument_hint: Some("[instructions]".into()),
                },
                SlashCommandInfo {
                    name: "model".into(),
                    description: "Switch active model".into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(agent),
                    argument_hint: Some("[model]".into()),
                },
                SlashCommandInfo {
                    name: "clear".into(),
                    description: "Clear draft and start clean".into(),
                    source: SlashCommandSource::AgentBuiltin,
                    agent: Some(agent),
                    argument_hint: None,
                },
                SlashCommandInfo {
                    name: "files".into(),
                    description: "Open File Explorer".into(),
                    source: SlashCommandSource::Workspace,
                    agent: None,
                    argument_hint: None,
                },
                SlashCommandInfo {
                    name: "diff".into(),
                    description: "Open Git Diff panel".into(),
                    source: SlashCommandSource::Workspace,
                    agent: None,
                    argument_hint: None,
                },
                SlashCommandInfo {
                    name: "browser".into(),
                    description: "Open Built-in Browser".into(),
                    source: SlashCommandSource::Workspace,
                    agent: None,
                    argument_hint: Some("[url]".into()),
                },
            ];
            for sk in &data.skills {
                if sk.enabled_for_agents.contains(&agent) {
                    cmds.push(SlashCommandInfo {
                        name: if agent == AgentKind::Pi { format!("skill:{}", sk.name) } else { sk.name.clone() },
                        description: sk.description.clone(),
                        source: SlashCommandSource::Skill,
                        agent: Some(agent),
                        argument_hint: Some("[args]".into()),
                    });
                }
            }
            Ok(RpcResponse::SlashCommands(cmds))
        }
        RpcRequest::ListWorkspaceDir(ListWorkspaceDirParams { rel_path, .. }) => {
            let entries = if rel_path.as_deref().unwrap_or("").is_empty() {
                vec![
                    WorkspaceDirEntry {
                        name: "src".into(),
                        rel_path: "src".into(),
                        is_dir: true,
                        size_bytes: 0,
                        git_status: WorkspaceFileGitStatus::Modified,
                    },
                    WorkspaceDirEntry {
                        name: "README.md".into(),
                        rel_path: "README.md".into(),
                        is_dir: false,
                        size_bytes: 1240,
                        git_status: WorkspaceFileGitStatus::None,
                    },
                ]
            } else {
                vec![WorkspaceDirEntry {
                    name: "lib.rs".into(),
                    rel_path: "src/lib.rs".into(),
                    is_dir: false,
                    size_bytes: 512,
                    git_status: WorkspaceFileGitStatus::Modified,
                }]
            };
            Ok(RpcResponse::WorkspaceDirEntries(entries))
        }
        RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams { rel_path, .. }) => Ok(RpcResponse::WorkspaceFilePreview(Box::new(WorkspaceFilePreview {
            rel_path: rel_path.clone(),
            kind: WorkspaceFileContentKind::Text,
            size_bytes: 42,
            line_count: 2,
            language: Some("rust".into()),
            text: Some(format!("// Preview of {rel_path}\npub fn ok() {{}}\n")),
            base64_data: None,
            mime_type: Some("text/plain".into()),
            git_status: WorkspaceFileGitStatus::Modified,
            is_external: false,
            full_path: Some(format!("/repo/{rel_path}")),
            document_format: None,
            rendered_pages: Vec::new(),
            total_pages: None,
            renderer_engine: None,
            structured_doc: None,
        }))),
        RpcRequest::ReadHostFile { path, .. } => Ok(RpcResponse::WorkspaceFilePreview(Box::new(WorkspaceFilePreview {
            rel_path: path.clone(),
            kind: WorkspaceFileContentKind::Text,
            size_bytes: 36,
            line_count: 1,
            language: Some("markdown".into()),
            text: Some(format!("# External preview of {path}\n")),
            base64_data: None,
            mime_type: Some("text/plain".into()),
            git_status: WorkspaceFileGitStatus::None,
            is_external: true,
            full_path: Some(path),
            document_format: None,
            rendered_pages: Vec::new(),
            total_pages: None,
            renderer_engine: None,
            structured_doc: None,
        }))),
        RpcRequest::SetWatchedWorkspace { .. } => Ok(RpcResponse::Ok),
        RpcRequest::SearchWorkspaceFiles(SearchWorkspaceFilesParams { query, .. }) => {
            let all = vec![
                WorkspaceDirEntry {
                    name: "lib.rs".into(),
                    rel_path: "src/lib.rs".into(),
                    is_dir: false,
                    size_bytes: 512,
                    git_status: WorkspaceFileGitStatus::Modified,
                },
                WorkspaceDirEntry {
                    name: "README.md".into(),
                    rel_path: "README.md".into(),
                    is_dir: false,
                    size_bytes: 1240,
                    git_status: WorkspaceFileGitStatus::None,
                },
            ];
            let q = query.to_ascii_lowercase();
            Ok(RpcResponse::WorkspaceDirEntries(
                all.into_iter().filter(|e| q.is_empty() || e.rel_path.to_ascii_lowercase().contains(&q)).collect(),
            ))
        }
        RpcRequest::ListSkills { .. } => Ok(RpcResponse::Skills(data.skills.clone())),
        RpcRequest::ReadSkillMarkdown { skill_path } => Ok(RpcResponse::SkillMarkdown {
            path: format!("{skill_path}/SKILL.md"),
            content: "---\nname: demo\ndescription: Demo skill\n---\n\n# Demo\n".into(),
            read_only: false,
        }),
        RpcRequest::SaveSkill(p) => {
            let SaveSkillParams {
                name,
                description,
                scope,
                owner_agent,
                ..
            } = *p;
            let path = format!("/home/user/.agents/skills/{name}");
            let enabled_agents = data.info.enabled_agents.clone();
            data.skills.retain(|s| s.path != path);
            data.skills.push(SkillEntryDto {
                id: path.clone(),
                name,
                description,
                path,
                scope,
                read_only: false,
                owner_agent,
                enabled_for_agents: enabled_agents,
                validation_warnings: vec![],
            });
            Ok(RpcResponse::Skills(data.skills.clone()))
        }
        RpcRequest::DeleteSkill { skill_path } => {
            data.skills.retain(|s| s.path != skill_path);
            Ok(RpcResponse::Skills(data.skills.clone()))
        }
        RpcRequest::SetSkillAgentEnabled(SetSkillAgentEnabledParams { skill_path, agent, enabled }) => {
            if let Some(sk) = data.skills.iter_mut().find(|s| s.path == skill_path) {
                if enabled {
                    if !sk.enabled_for_agents.contains(&agent) {
                        sk.enabled_for_agents.push(agent);
                    }
                } else {
                    sk.enabled_for_agents.retain(|a| *a != agent);
                }
            }
            Ok(RpcResponse::Skills(data.skills.clone()))
        }
        RpcRequest::ListSkillFiles { skill_path } => Ok(RpcResponse::SkillFiles {
            skill_path,
            read_only: false,
            files: vec![SkillFileEntry {
                rel_path: "SKILL.md".into(),
                is_dir: false,
                size_bytes: 64,
            }],
        }),
        RpcRequest::ReadSkillFile(SkillFileKeyParams { rel_path, .. }) => Ok(RpcResponse::SkillFileContent {
            rel_path,
            content: "---\nname: demo\ndescription: Demo skill\n---\n\n# Demo\n".into(),
            read_only: false,
        }),
        RpcRequest::SaveSkillPackage(p) => {
            let SaveSkillPackageParams {
                name,
                description,
                scope,
                owner_agent,
                ..
            } = *p;
            let path = format!("/home/user/.agents/skills/{name}");
            let enabled_agents = data.info.enabled_agents.clone();
            data.skills.retain(|s| s.path != path);
            data.skills.push(SkillEntryDto {
                id: path.clone(),
                name,
                description,
                path,
                scope,
                read_only: false,
                owner_agent,
                enabled_for_agents: enabled_agents,
                validation_warnings: vec![],
            });
            Ok(RpcResponse::Skills(data.skills.clone()))
        }
        RpcRequest::GetHostWorkspaceSettings => Ok(RpcResponse::HostWorkspaceSettings(Box::new(data.workspace_settings.clone()))),
        RpcRequest::SaveHostWorkspaceSettings { settings } => {
            data.workspace_settings = (*settings).clone();
            Ok(RpcResponse::HostWorkspaceSettings(settings))
        }
        RpcRequest::SendTestPush => Ok(RpcResponse::PushTestResult {
            attempted: 1,
            delivered: 1,
            detail: "Encrypted test notification queued for 1/1 device(s)".into(),
        }),
        RpcRequest::ScanNativeHistory | RpcRequest::RestoreHiddenNativeSessions => Ok(RpcResponse::Threads(
            data.threads
                .iter()
                .filter(|t| !t.summary.archived && data.info.enabled_agents.contains(&t.summary.agent))
                .map(|t| t.summary.clone())
                .collect(),
        )),
        RpcRequest::OpenTerminalSession(OpenTerminalSessionParams { cwd, .. }) => {
            let sid = format!("term-mem-{}", data.seq + 1);
            data.seq += 1;
            let resolved_cwd = cwd.unwrap_or_else(|| data.info.home_dir.clone());
            let seq = data.seq;
            let host_id = data.info.host_id.clone();
            data.events.push_back(RpcEventEnvelope {
                event_seq: seq,
                host_id,
                timestamp: now,
                event: RpcEvent::TerminalOutput {
                    session_id: sid.clone(),
                    data_base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, format!("akmux-host:{resolved_cwd}$ ")),
                },
            });
            Ok(RpcResponse::TerminalSession {
                session_id: sid,
                shell_label: "sh".into(),
                cwd: resolved_cwd,
            })
        }
        RpcRequest::TerminalWrite(TerminalWriteParams { session_id, data_base64 }) => {
            if let Ok(bytes) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &data_base64) {
                let txt = String::from_utf8_lossy(&bytes);
                if txt.contains("exit\r") || txt.contains("exit\n") {
                    data.seq += 1;
                    let seq = data.seq;
                    let host_id = data.info.host_id.clone();
                    data.events.push_back(RpcEventEnvelope {
                        event_seq: seq,
                        host_id,
                        timestamp: now,
                        event: RpcEvent::TerminalExited { session_id, exit_code: Some(0) },
                    });
                }
            }
            Ok(RpcResponse::Ok)
        }
        RpcRequest::TerminalResize(_) | RpcRequest::CloseTerminalSession { .. } => Ok(RpcResponse::Ok),
        other => handle_browser_and_plugin_request(data, now, other),
    }
}
