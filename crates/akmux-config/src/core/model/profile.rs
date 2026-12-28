use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{credential_ref, validate_credential_ref, validate_url, ProfileMode, ToolId, WireProtocol};
use crate::core::error::{Error, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile
{
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mode: ProfileMode,
    #[serde(default)]
    pub credential_ref: Option<String>,
    #[serde(default)]
    pub antigravity: Option<AntigravityProfile>,
    #[serde(default)]
    pub codex: Option<CodexProfile>,
    #[serde(default)]
    pub pi: Option<PiProfile>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl Profile
{
    pub fn validate(&self, tool: ToolId) -> Result<()>
    {
        if self.id.trim().is_empty() {
            return Err(Error::invalid("profile id must not be empty"));
        }
        if self.name.trim().is_empty() {
            return Err(Error::invalid(format!("profile {} has no name", self.id)));
        }
        match self.mode {
            ProfileMode::Official => {
                if self.credential_ref.is_some() {
                    return Err(Error::invalid(format!("official profile {} must not reference a credential", self.id)));
                }
            }
            ProfileMode::ThirdParty => {
                if self.credential_ref.as_deref().unwrap_or("").trim().is_empty() {
                    return Err(Error::invalid(format!("third-party profile {} must reference a credential", self.id)));
                }
                if let Some(reference) = &self.credential_ref {
                    validate_credential_ref(reference)?;
                }
            }
        }

        match tool {
            ToolId::Antigravity => {
                if self.mode == ProfileMode::ThirdParty {
                    let settings = self
                        .antigravity
                        .as_ref()
                        .ok_or_else(|| Error::invalid(format!("profile {} has no Antigravity settings", self.id)))?;
                    settings.validate()?;
                }
            }
            ToolId::Codex => {
                if self.mode == ProfileMode::ThirdParty {
                    let settings = self.codex.as_ref().ok_or_else(|| Error::invalid(format!("profile {} has no Codex settings", self.id)))?;
                    settings.validate()?;
                }
            }
            ToolId::Pi => {
                if self.mode == ProfileMode::ThirdParty {
                    let settings = self.pi.as_ref().ok_or_else(|| Error::invalid(format!("profile {} has no Pi settings", self.id)))?;
                    settings.validate()?;
                }
            }
        }
        Ok(())
    }

    pub fn credential_reference(&self, target_id: &str, tool: ToolId) -> Option<String>
    {
        if self.mode != ProfileMode::ThirdParty {
            return None;
        }
        self.credential_ref.clone().or_else(|| Some(credential_ref(target_id, tool, &self.id)))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AntigravityProfile
{
    pub url: String,
    #[serde(default)]
    pub wire_protocol: WireProtocol,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl AntigravityProfile
{
    pub fn validate(&self) -> Result<()>
    {
        validate_url(&self.url, true)?;
        Ok(())
    }
}

pub fn codex_provider_name(profile: &Profile) -> String
{
    let trimmed = profile.name.trim();
    if trimmed.is_empty() {
        "Akmux Provider".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodexProfile
{
    pub base_url: String,
    #[serde(default)]
    pub catalog: Option<crate::core::catalog::CodexCatalog>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl CodexProfile
{
    pub fn validate(&self) -> Result<()>
    {
        validate_url(&self.base_url, false)?;
        if let Some(catalog) = &self.catalog {
            catalog.validate()?;
        }
        Ok(())
    }

    pub fn default_model(&self) -> Option<&crate::core::catalog::CodexModel>
    {
        self.catalog.as_ref()?.default_model()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PiModel
{
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub api: Option<String>,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PiProfile
{
    #[serde(default = "default_pi_provider_id")]
    pub provider_id: String,
    pub base_url: String,
    #[serde(default = "default_pi_api_name")]
    pub api: String,
    #[serde(default)]
    pub models: Vec<PiModel>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

fn default_pi_provider_id() -> String
{
    "akmux".into()
}

fn default_pi_api_name() -> String
{
    "openai-responses".into()
}

impl PiProfile
{
    pub fn validate(&self) -> Result<()>
    {
        if self.provider_id.trim().is_empty() {
            return Err(Error::invalid("Pi provider_id must not be empty"));
        }
        validate_url(&self.base_url, false)?;
        if self.api.trim().is_empty() {
            return Err(Error::invalid("Pi api type must not be empty"));
        }
        Ok(())
    }
}
