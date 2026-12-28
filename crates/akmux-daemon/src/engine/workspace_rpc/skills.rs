//! Workspace RPC handlers for Multi-Agent Skills management and packaging.

use std::path::PathBuf;
use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_join_err, DaemonEngine, RpcCallerContext};

impl DaemonEngine
{
    pub(super) async fn handle_skills_rpc(self: &Arc<Self>, req: RpcRequest, caller: RpcCallerContext) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::ListSkills { cwd } => {
                let cwd_pb = match cwd.filter(|s| !s.trim().is_empty()) {
                    Some(c) => Some(PathBuf::from(self.validate_workspace_cwd(&c)?)),
                    None => None,
                };
                let enabled_vec = self.enabled_agents_vec();
                let mgr = self.skills.clone();
                let agents = self.agents.clone();
                let list = tokio::task::spawn_blocking(move || mgr.list_skills_with_registry(&agents, &enabled_vec, cwd_pb.as_deref()))
                    .await
                    .map_err(map_join_err)?;
                Ok(RpcResponse::Skills(list))
            }
            RpcRequest::ReadSkillMarkdown { skill_path } => {
                let extra_cwds = self.registered_skill_cwds(None);
                let mgr = self.skills.clone();
                let (path, content, read_only) = tokio::task::spawn_blocking(move || mgr.read_skill_markdown(&skill_path, &extra_cwds))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::SkillMarkdown { path, content, read_only })
            }
            RpcRequest::SaveSkill(params) => {
                let SaveSkillParams {
                    name,
                    description,
                    markdown_body,
                    scope,
                    owner_agent,
                    cwd,
                    existing_path,
                } = *params;
                if let Some(a) = owner_agent {
                    self.require_agent_enabled(a)?;
                }
                let cwd_pb = match cwd.filter(|s| !s.trim().is_empty()) {
                    Some(c) => Some(PathBuf::from(self.validate_workspace_cwd(&c)?)),
                    None => None,
                };
                let extra_cwds = self.registered_skill_cwds(cwd_pb.as_deref());
                let enabled_vec = self.enabled_agents_vec();
                let mgr = self.skills.clone();
                let agents = self.agents.clone();
                let list = tokio::task::spawn_blocking(move || {
                    mgr.save_skill(
                        &name,
                        &description,
                        &markdown_body,
                        scope,
                        owner_agent,
                        cwd_pb.as_deref(),
                        existing_path.as_deref(),
                        &extra_cwds,
                    )?;
                    Ok::<_, RpcError>(mgr.list_skills_with_registry(&agents, &enabled_vec, cwd_pb.as_deref()))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::SkillsUpdated { skills: list.clone() });
                Ok(RpcResponse::Skills(list))
            }
            RpcRequest::ListSkillFiles { skill_path } => {
                let extra_cwds = self.registered_skill_cwds(None);
                let mgr = self.skills.clone();
                let (path, read_only, files) = tokio::task::spawn_blocking(move || mgr.list_skill_files(&skill_path, &extra_cwds))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::SkillFiles {
                    skill_path: path,
                    read_only,
                    files,
                })
            }
            RpcRequest::ReadSkillFile(SkillFileKeyParams { skill_path, rel_path }) => {
                let extra_cwds = self.registered_skill_cwds(None);
                let mgr = self.skills.clone();
                let (rel, content, read_only) = tokio::task::spawn_blocking(move || mgr.read_skill_file(&skill_path, &rel_path, &extra_cwds))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::SkillFileContent {
                    rel_path: rel,
                    content,
                    read_only,
                })
            }
            RpcRequest::SaveSkillFile(SaveSkillFileParams { skill_path, rel_path, content }) => {
                let extra_cwds = self.registered_skill_cwds(None);
                let mgr = self.skills.clone();
                tokio::task::spawn_blocking(move || mgr.save_skill_file(&skill_path, &rel_path, &content, &extra_cwds))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::DeleteSkillFile(SkillFileKeyParams { skill_path, rel_path }) => {
                let extra_cwds = self.registered_skill_cwds(None);
                let mgr = self.skills.clone();
                tokio::task::spawn_blocking(move || mgr.delete_skill_file(&skill_path, &rel_path, &extra_cwds))
                    .await
                    .map_err(map_join_err)??;
                Ok(RpcResponse::Ok)
            }
            RpcRequest::SaveSkillPackage(params) => {
                let SaveSkillPackageParams {
                    name,
                    description,
                    scope,
                    owner_agent,
                    cwd,
                    existing_path,
                    files,
                } = *params;
                if let Some(a) = owner_agent {
                    self.require_agent_enabled(a)?;
                }
                let cwd_pb = match cwd.filter(|s| !s.trim().is_empty()) {
                    Some(c) => Some(PathBuf::from(self.validate_workspace_cwd(&c)?)),
                    None => None,
                };
                let extra_cwds = self.registered_skill_cwds(cwd_pb.as_deref());
                let enabled_vec = self.enabled_agents_vec();
                let mgr = self.skills.clone();
                let agents = self.agents.clone();
                let list = tokio::task::spawn_blocking(move || {
                    mgr.save_skill_package(&name, &description, scope, owner_agent, cwd_pb.as_deref(), existing_path.as_deref(), &files, &extra_cwds)?;
                    Ok::<_, RpcError>(mgr.list_skills_with_registry(&agents, &enabled_vec, cwd_pb.as_deref()))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::SkillsUpdated { skills: list.clone() });
                Ok(RpcResponse::Skills(list))
            }
            RpcRequest::ImportSkill(ImportSkillParams { source, scope, owner_agent, cwd }) => {
                if caller != RpcCallerContext::Local {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, "importing skills requires a local host session"));
                }
                if let Some(a) = owner_agent {
                    self.require_agent_enabled(a)?;
                }
                let cwd_pb = match cwd.filter(|s| !s.trim().is_empty()) {
                    Some(c) => Some(PathBuf::from(self.validate_workspace_cwd(&c)?)),
                    None => None,
                };
                let enabled_vec = self.enabled_agents_vec();
                let mgr = self.skills.clone();
                let agents = self.agents.clone();
                let list = tokio::task::spawn_blocking(move || {
                    mgr.import_skill(&source, scope, owner_agent, cwd_pb.as_deref())?;
                    Ok::<_, RpcError>(mgr.list_skills_with_registry(&agents, &enabled_vec, cwd_pb.as_deref()))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::SkillsUpdated { skills: list.clone() });
                Ok(RpcResponse::Skills(list))
            }
            RpcRequest::DeleteSkill { skill_path } => {
                let extra_cwds = self.registered_skill_cwds(None);
                let enabled_vec = self.enabled_agents_vec();
                let mgr = self.skills.clone();
                let agents = self.agents.clone();
                let list = tokio::task::spawn_blocking(move || {
                    mgr.delete_skill(&skill_path, &extra_cwds)?;
                    Ok::<_, RpcError>(mgr.list_skills_with_registry(&agents, &enabled_vec, None))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::SkillsUpdated { skills: list.clone() });
                Ok(RpcResponse::Skills(list))
            }
            RpcRequest::SetSkillAgentEnabled(SetSkillAgentEnabledParams { skill_path, agent, enabled }) => {
                self.require_agent_enabled(agent)?;
                let extra_cwds = self.registered_skill_cwds(None);
                let enabled_vec = self.enabled_agents_vec();
                let mgr = self.skills.clone();
                let agents = self.agents.clone();
                let list = tokio::task::spawn_blocking(move || {
                    mgr.set_skill_agent_enabled_with_registry(&agents, &skill_path, agent, enabled, &extra_cwds)?;
                    Ok::<_, RpcError>(mgr.list_skills_with_registry(&agents, &enabled_vec, None))
                })
                .await
                .map_err(map_join_err)??;
                self.events.publish(RpcEvent::SkillsUpdated { skills: list.clone() });
                Ok(RpcResponse::Skills(list))
            }
            _ => unreachable!("routed exclusively from handle_workspace_rpc"),
        }
    }
}
