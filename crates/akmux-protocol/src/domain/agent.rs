//! Data-driven Agent ID, Agent Descriptor metadata, and capability declarations (`ADR-0001`).

use std::fmt;

use serde::{Deserialize, Serialize};

use super::AgentKind;

/// Open, validated canonical lowercase identifier for any coding CLI Agent (e.g. `"codex"`, `"antigravity"`, `"pi"`, `"opencode"`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentId(String);

impl AgentId
{
    pub fn new(raw: impl AsRef<str>) -> Result<Self, String>
    {
        let s = raw.as_ref().trim().to_ascii_lowercase();
        let valid =
            !s.is_empty() && s.len() <= 48 && s.as_bytes()[0].is_ascii_lowercase() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'));
        if valid {
            Ok(Self(s))
        } else {
            Err(format!("invalid agent id `{}`", raw.as_ref()))
        }
    }

    pub fn from_kind(kind: AgentKind) -> Self
    {
        Self(kind.key().to_owned())
    }

    pub fn as_str(&self) -> &str
    {
        &self.0
    }

    pub fn try_as_kind(&self) -> Option<AgentKind>
    {
        match self.0.as_str() {
            "codex" => Some(AgentKind::Codex),
            "antigravity" => Some(AgentKind::Antigravity),
            "pi" => Some(AgentKind::Pi),
            _ => None,
        }
    }
}

impl From<AgentKind> for AgentId
{
    fn from(kind: AgentKind) -> Self
    {
        Self::from_kind(kind)
    }
}

impl AsRef<str> for AgentId
{
    fn as_ref(&self) -> &str
    {
        &self.0
    }
}

impl fmt::Display for AgentId
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        f.write_str(&self.0)
    }
}

/// Whether model selection applies per-Thread or globally across all Threads of an Agent on a Host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentModelScope
{
    #[default]
    PerThread,
    Global,
}

/// Provider configuration workbench form kind supported by an Agent on Desktop/Mobile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderUiKind
{
    #[default]
    None,
    CodexToml,
    AntigravityGateway,
    PiModels,
    GenericOpenAiEnv,
}

/// Optional capabilities exposed by an `AgentAdapter` on a Host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities
{
    #[serde(default)]
    pub native_history: bool,
    #[serde(default)]
    pub external_session_lock: bool,
    #[serde(default)]
    pub dynamic_models: bool,
    #[serde(default)]
    pub thinking_levels: bool,
    #[serde(default)]
    pub orchestrator_mode: bool,
    #[serde(default)]
    pub skills: bool,
    #[serde(default)]
    pub mcp_config: bool,
    #[serde(default)]
    pub provider_config: bool,
    #[serde(default)]
    pub native_rename: bool,
    #[serde(default)]
    pub native_delete: bool,
}

/// Host-published metadata & capabilities describing one registered Agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDescriptor
{
    pub id: AgentKind,
    pub key: String,
    pub display_name: String,
    pub executable: String,
    /// Icon identifier resolved by Desktop/Mobile (unknown remote keys fall back to a generic icon).
    pub icon_key: String,
    #[serde(default)]
    pub model_scope: AgentModelScope,
    #[serde(default)]
    pub default_context_window: u64,
    #[serde(default)]
    pub provider_ui_kind: ProviderUiKind,
    #[serde(default)]
    pub capabilities: AgentCapabilities,
}

impl AgentDescriptor
{
    /// Open canonical `AgentId` for this descriptor (supports future non-enum remote Agents).
    pub fn agent_id(&self) -> AgentId
    {
        AgentId::new(&self.key).unwrap_or_else(|_| AgentId::from_kind(self.id))
    }
    /// Canonical descriptor for built-in Agents (used by Adapters, tests, and offline fallback).
    pub fn builtin_for(agent: AgentKind) -> Self
    {
        match agent {
            AgentKind::Codex => Self {
                id: AgentKind::Codex,
                key: "codex".into(),
                display_name: "Codex".into(),
                executable: "codex".into(),
                icon_key: "codex".into(),
                model_scope: AgentModelScope::PerThread,
                default_context_window: 200_000,
                provider_ui_kind: ProviderUiKind::CodexToml,
                capabilities: AgentCapabilities {
                    native_history: true,
                    external_session_lock: true,
                    dynamic_models: true,
                    thinking_levels: true,
                    orchestrator_mode: false,
                    skills: true,
                    mcp_config: true,
                    provider_config: true,
                    native_rename: true,
                    native_delete: true,
                },
            },
            AgentKind::Antigravity => Self {
                id: AgentKind::Antigravity,
                key: "antigravity".into(),
                display_name: "Antigravity".into(),
                executable: "agy".into(),
                icon_key: "antigravity".into(),
                model_scope: AgentModelScope::Global,
                default_context_window: 1_048_576,
                provider_ui_kind: ProviderUiKind::AntigravityGateway,
                capabilities: AgentCapabilities {
                    native_history: true,
                    external_session_lock: true,
                    dynamic_models: true,
                    thinking_levels: true,
                    orchestrator_mode: true,
                    skills: true,
                    mcp_config: true,
                    provider_config: true,
                    native_rename: true,
                    native_delete: true,
                },
            },
            AgentKind::Pi => Self {
                id: AgentKind::Pi,
                key: "pi".into(),
                display_name: "Pi".into(),
                executable: "pi".into(),
                icon_key: "pi".into(),
                model_scope: AgentModelScope::PerThread,
                default_context_window: 200_000,
                provider_ui_kind: ProviderUiKind::PiModels,
                capabilities: AgentCapabilities {
                    native_history: true,
                    external_session_lock: true,
                    dynamic_models: true,
                    thinking_levels: true,
                    orchestrator_mode: false,
                    skills: true,
                    mcp_config: true,
                    provider_config: true,
                    native_rename: true,
                    native_delete: true,
                },
            },
        }
    }

    pub fn builtin_all() -> Vec<Self>
    {
        AgentKind::ALL.into_iter().map(Self::builtin_for).collect()
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn agent_id_validates_canonical_open_identifiers()
    {
        assert_eq!(AgentId::new("OpenCode").unwrap().as_str(), "opencode");
        assert_eq!(AgentId::new("gemini-cli_2").unwrap().as_str(), "gemini-cli_2");
        assert_eq!(AgentId::new("codex").unwrap().try_as_kind(), Some(AgentKind::Codex));
        assert_eq!(AgentId::new("opencode").unwrap().try_as_kind(), None);
        assert!(AgentId::new("").is_err());
        assert!(AgentId::new("1invalid").is_err());
        assert!(AgentId::new("../escape").is_err());
    }
}
