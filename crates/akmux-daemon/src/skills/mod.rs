//! Multi-Agent Skill Manager (`docs/desktop-ui-spec.md` `ST-SKL-01`~`ST-SKL-10`).
//!
//! Design invariants:
//! - Respects the Host's `enabled_agents` gate: only discovers and toggles skills for enabled Agents.
//! - Discovers shared (`~/.agents/skills`, `<cwd>/.agents/skills`) AND per-Agent native skill dirs
//!   (`~/.codex/skills`, `~/.gemini/antigravity-cli/skills`, `~/.pi/agent/skills`), deduplicating by
//!   canonical directory path so symlinked trees (e.g. `antigravity-cli/skills -> ~/.agents/skills`)
//!   appear once cleanly as `SharedGlobal` without ever breaking or deleting symlinks.
//! - Toggles per-Agent enable/disable strictly through each CLI's native config mechanism:
//!   - Codex: `~/.codex/config.toml` `[[skills.config]]` (`path`, `enabled`) via `toml_edit`
//!   - Pi: `~/.pi/agent/settings.json` `disabledSkills` (preserving all other keys)
//!   - Antigravity: `~/.gemini/antigravity-cli/settings.json` `disabledSkills` (preserving all other keys)

pub(crate) mod config;
mod fs_ops;
mod import;
mod package;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use akmux_protocol::*;

use config::{read_codex_disabled_paths, read_json_disabled_skills, write_codex_skill_enabled, write_json_skill_disabled};
use fs_ops::{collect_skill_dirs, is_readonly_skill_path, read_confined_skill_md};

pub use fs_ops::parse_skill_frontmatter;

#[derive(Clone, Debug)]
pub struct SkillRoots
{
    pub shared_global: PathBuf,
    pub codex_home: PathBuf,
    pub agy_home: PathBuf,
    pub pi_home: PathBuf,
}

impl SkillRoots
{
    pub fn for_home(home: &Path) -> Self
    {
        let codex_home = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));
        let agy_home = std::env::var_os("AGY_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".gemini").join("antigravity-cli"));
        let pi_home = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from).unwrap_or_else(|| home.join(".pi").join("agent"));
        Self {
            shared_global: home.join(".agents").join("skills"),
            codex_home,
            agy_home,
            pi_home,
        }
    }

    pub fn agent_skills_dir(&self, agent: AgentKind) -> PathBuf
    {
        match agent {
            AgentKind::Codex => self.codex_home.join("skills"),
            AgentKind::Antigravity => self.agy_home.join("skills"),
            AgentKind::Pi => self.pi_home.join("skills"),
        }
    }

    fn managed_writable_roots(&self, extra_cwds: &[PathBuf]) -> Vec<PathBuf>
    {
        let mut out = vec![
            self.shared_global.clone(),
            self.codex_home.join("skills"),
            self.agy_home.join("skills"),
            self.pi_home.join("skills"),
        ];
        for c in extra_cwds {
            out.push(c.join(".agents").join("skills"));
            out.push(c.join(".codex").join("skills"));
            out.push(c.join(".pi").join("skills"));
        }
        out
    }

    fn managed_readable_roots(&self, extra_cwds: &[PathBuf]) -> Vec<PathBuf>
    {
        let mut out = self.managed_writable_roots(extra_cwds);
        out.push(self.agy_home.join("builtin").join("skills"));
        out
    }
}

pub struct SkillManager
{
    pub(super) roots: SkillRoots,
}

impl SkillManager
{
    pub fn new(roots: SkillRoots) -> Self
    {
        Self { roots }
    }

    pub fn list_skills_with_registry(&self, registry: &crate::agents::AgentRegistry, enabled_agents: &[AgentKind], cwd: Option<&Path>) -> Vec<SkillEntryDto>
    {
        if enabled_agents.is_empty() {
            return Vec::new();
        }
        let enabled_set: BTreeSet<AgentKind> = enabled_agents.iter().copied().collect();
        let mut disabled_by_agent: BTreeMap<AgentKind, BTreeSet<String>> = BTreeMap::new();
        let mut scan_roots: Vec<(PathBuf, SkillScope, Option<AgentKind>)> = Vec::new();
        scan_roots.push((self.roots.shared_global.clone(), SkillScope::SharedGlobal, None));
        if let Some(c) = cwd {
            scan_roots.push((c.join(".agents").join("skills"), SkillScope::Project, None));
        }
        for &agent in enabled_agents {
            let Some(adapter) = registry.get(agent) else {
                continue;
            };
            let Some(sc) = adapter.skill_config() else {
                continue;
            };
            disabled_by_agent.insert(agent, sc.read_disabled_skills());
            scan_roots.push((sc.skills_dir(), SkillScope::AgentGlobal, Some(agent)));
            if let Some(builtin) = sc.builtin_skills_dir() {
                scan_roots.push((builtin, SkillScope::Builtin, Some(agent)));
            }
            if let Some(c) = cwd {
                if let Some(proj) = sc.project_skills_dir(c) {
                    scan_roots.push((proj, SkillScope::Project, Some(agent)));
                }
            }
        }
        self.collect_skills_from_roots(scan_roots, enabled_agents, &enabled_set, &disabled_by_agent)
    }

    pub fn list_skills(&self, enabled_agents: &[AgentKind], cwd: Option<&Path>) -> Vec<SkillEntryDto>
    {
        if enabled_agents.is_empty() {
            return Vec::new();
        }
        let enabled_set: BTreeSet<AgentKind> = enabled_agents.iter().copied().collect();
        let mut disabled_by_agent: BTreeMap<AgentKind, BTreeSet<String>> = BTreeMap::new();
        if enabled_set.contains(&AgentKind::Codex) {
            disabled_by_agent.insert(AgentKind::Codex, read_codex_disabled_paths(&self.roots.codex_home.join("config.toml")));
        }
        if enabled_set.contains(&AgentKind::Antigravity) {
            disabled_by_agent.insert(AgentKind::Antigravity, read_json_disabled_skills(&self.roots.agy_home.join("settings.json")));
        }
        if enabled_set.contains(&AgentKind::Pi) {
            disabled_by_agent.insert(AgentKind::Pi, read_json_disabled_skills(&self.roots.pi_home.join("settings.json")));
        }
        let mut scan_roots: Vec<(PathBuf, SkillScope, Option<AgentKind>)> = Vec::new();
        scan_roots.push((self.roots.shared_global.clone(), SkillScope::SharedGlobal, None));
        if let Some(c) = cwd {
            scan_roots.push((c.join(".agents").join("skills"), SkillScope::Project, None));
        }
        for &agent in enabled_agents {
            scan_roots.push((self.roots.agent_skills_dir(agent), SkillScope::AgentGlobal, Some(agent)));
            if agent == AgentKind::Antigravity {
                scan_roots.push((self.roots.agy_home.join("builtin").join("skills"), SkillScope::Builtin, Some(AgentKind::Antigravity)));
            }
            if let Some(c) = cwd {
                match agent {
                    AgentKind::Codex => scan_roots.push((c.join(".codex").join("skills"), SkillScope::Project, Some(AgentKind::Codex))),
                    AgentKind::Pi => scan_roots.push((c.join(".pi").join("skills"), SkillScope::Project, Some(AgentKind::Pi))),
                    AgentKind::Antigravity => {}
                }
            }
        }
        self.collect_skills_from_roots(scan_roots, enabled_agents, &enabled_set, &disabled_by_agent)
    }

    fn collect_skills_from_roots(
        &self,
        scan_roots: Vec<(PathBuf, SkillScope, Option<AgentKind>)>,
        enabled_agents: &[AgentKind],
        enabled_set: &BTreeSet<AgentKind>,
        disabled_by_agent: &BTreeMap<AgentKind, BTreeSet<String>>,
    ) -> Vec<SkillEntryDto>
    {
        let mut by_canon: BTreeMap<String, SkillEntryDto> = BTreeMap::new();

        for (dir, base_scope, owner_agent) in scan_roots {
            if !dir.is_dir() {
                continue;
            }
            let mut skill_dirs = Vec::new();
            collect_skill_dirs(&dir, 0, &mut skill_dirs);
            for skill_dir in skill_dirs {
                let canon = crate::storage::canonicalize_clean(&skill_dir).unwrap_or_else(|_| skill_dir.clone());
                let canon_str = canon.to_string_lossy().into_owned();
                if by_canon.contains_key(&canon_str) {
                    continue;
                }
                let is_builtin = base_scope == SkillScope::Builtin || skill_dir.components().any(|c| matches!(c.as_os_str().to_str(), Some(".system" | "builtin")));
                let scope = if is_builtin { SkillScope::Builtin } else { base_scope };
                let raw = read_confined_skill_md(&canon).map(|(_, body)| body).unwrap_or_default();
                let (fm_name, fm_desc, warnings) = parse_skill_frontmatter(&raw);
                let fallback_name = skill_dir.file_name().and_then(|n| n.to_str()).unwrap_or("skill").to_owned();
                let name = fm_name.filter(|s| !s.is_empty()).unwrap_or(fallback_name);

                let applicable_agents: Vec<AgentKind> = match owner_agent {
                    Some(owner) if scope != SkillScope::SharedGlobal => {
                        if enabled_set.contains(&owner) {
                            vec![owner]
                        } else {
                            vec![]
                        }
                    }
                    _ => enabled_agents.to_vec(),
                };

                let enabled_for_agents: Vec<AgentKind> = applicable_agents
                    .into_iter()
                    .filter(|agent| disabled_by_agent.get(agent).is_none_or(|set| !set.contains(&canon_str) && !set.contains(&name)))
                    .collect();

                by_canon.insert(
                    canon_str.clone(),
                    SkillEntryDto {
                        id: canon_str.clone(),
                        name,
                        description: fm_desc,
                        path: canon_str,
                        scope,
                        read_only: is_builtin,
                        owner_agent,
                        enabled_for_agents,
                        validation_warnings: warnings,
                    },
                );
            }
        }

        let mut list: Vec<SkillEntryDto> = by_canon.into_values().collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        list
    }

    /// Single confinement seam for all Skill reads, edits, toggles, and deletions (`H1`).
    pub(super) fn resolve_confined_skill_dir(&self, skill_path: &str, extra_cwds: &[PathBuf], require_writable: bool) -> Result<(PathBuf, bool), RpcError>
    {
        let target =
            crate::storage::canonicalize_clean(Path::new(skill_path)).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("skill `{skill_path}` not found: {e}")))?;
        let read_only = is_readonly_skill_path(&target);
        if require_writable && read_only {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "built-in system skills are read-only"));
        }
        let roots = if require_writable {
            self.roots.managed_writable_roots(extra_cwds)
        } else {
            self.roots.managed_readable_roots(extra_cwds)
        };
        let allowed = roots
            .into_iter()
            .any(|root| crate::storage::canonicalize_clean(&root).is_ok_and(|cr| target.starts_with(&cr) && target != cr));
        if !allowed {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "path is outside managed skill roots"));
        }
        Ok((target, read_only))
    }

    /// Toggles a Skill ON or OFF via `AgentRegistry` (`C1`).
    pub fn set_skill_agent_enabled_with_registry(
        &self,
        registry: &crate::agents::AgentRegistry,
        skill_path: &str,
        agent: AgentKind,
        enabled: bool,
        extra_cwds: &[PathBuf],
    ) -> Result<(), RpcError>
    {
        let (canon_pb, _) = self.resolve_confined_skill_dir(skill_path, extra_cwds, false)?;
        let canon = canon_pb.to_string_lossy().into_owned();
        let adapter = registry
            .get(agent)
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("agent `{}` not registered", agent.key())))?;
        let sc = adapter
            .skill_config()
            .ok_or_else(|| RpcError::new(RpcErrorCode::Unsupported, format!("{} does not support skill toggles", agent.display_name())))?;
        sc.set_skill_enabled(&canon, enabled)
    }

    /// Toggles a Skill ON or OFF for one specific Agent without breaking or deleting symlinks.
    pub fn set_skill_agent_enabled(&self, skill_path: &str, agent: AgentKind, enabled: bool, extra_cwds: &[PathBuf]) -> Result<(), RpcError>
    {
        let (canon_pb, _) = self.resolve_confined_skill_dir(skill_path, extra_cwds, false)?;
        let canon = canon_pb.to_string_lossy().into_owned();
        match agent {
            AgentKind::Codex => write_codex_skill_enabled(&self.roots.codex_home.join("config.toml"), &canon, enabled),
            AgentKind::Antigravity => write_json_skill_disabled(&self.roots.agy_home.join("settings.json"), &canon, !enabled),
            AgentKind::Pi => write_json_skill_disabled(&self.roots.pi_home.join("settings.json"), &canon, !enabled),
        }
    }

    pub(super) fn resolve_scope_parent(&self, scope: SkillScope, owner_agent: Option<AgentKind>, cwd: Option<&Path>) -> Result<PathBuf, RpcError>
    {
        match scope {
            SkillScope::SharedGlobal => Ok(self.roots.shared_global.clone()),
            SkillScope::AgentGlobal => {
                let agent = owner_agent.unwrap_or(AgentKind::Codex);
                Ok(self.roots.agent_skills_dir(agent))
            }
            SkillScope::Project => {
                let c = cwd.ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "project cwd required for Project scope skill"))?;
                Ok(c.join(".agents").join("skills"))
            }
            SkillScope::Builtin => Err(RpcError::new(RpcErrorCode::Unauthorized, "cannot write into Builtin scope")),
        }
    }
}
