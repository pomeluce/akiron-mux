mod defaults;
mod model;

#[cfg(test)]
mod tests;

pub use defaults::{common_codex_model_defaults, default_reasoning_description};
pub use model::CodexModel;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use self::defaults::{default_truncation_limit, default_truncation_mode};
use crate::core::error::{Error, Result};

pub const REASONING_EFFORTS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
pub const INPUT_MODALITIES: [&str; 3] = ["text", "image", "audio"];
pub const VERBOSITY_LEVELS: [&str; 3] = ["low", "medium", "high"];
pub const TRUNCATION_MODES: [&str; 2] = ["tokens", "bytes"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CodexCatalog
{
    #[serde(default)]
    pub models: Vec<CodexModel>,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl CodexCatalog
{
    pub fn validate(&self) -> Result<()>
    {
        if self.models.is_empty() {
            return Err(Error::invalid("Codex Catalog must contain at least one model"));
        }
        let mut slugs = BTreeSet::new();
        let mut defaults = 0usize;
        for model in &self.models {
            model.validate()?;
            if !slugs.insert(model.slug.clone()) {
                return Err(Error::invalid(format!("Codex Catalog contains duplicate slug {}", model.slug)));
            }
            if model.is_default {
                defaults += 1;
            }
        }
        if defaults != 1 {
            return Err(Error::invalid(format!("Codex Catalog must mark exactly one default model (found {defaults})")));
        }
        Ok(())
    }

    pub fn default_model(&self) -> Option<&CodexModel>
    {
        self.models.iter().find(|model| model.is_default)
    }

    /// Builds the JSON document understood by Codex's `model_catalog_json`.
    pub fn to_codex_json(&self) -> Result<Value>
    {
        self.validate()?;
        let mut next_secondary_priority = 1usize;
        let models = self
            .models
            .iter()
            .map(|model| {
                let priority = if model.is_default {
                    0
                } else {
                    let current = next_secondary_priority;
                    next_secondary_priority += 1;
                    current
                };
                model.to_codex_entry_with_priority(priority)
            })
            .collect::<Vec<_>>();
        Ok(json!({ "models": models }))
    }

    /// Parses either Codex's native `model_catalog_json` format or Akmux's
    /// internal `CodexCatalog` representation.
    pub fn from_codex_json(bytes: &[u8], default_slug: Option<&str>) -> Result<Self>
    {
        let value: Value = serde_json::from_slice(bytes).map_err(|error| Error::invalid(format!("invalid Codex Catalog JSON: {error}")))?;
        let obj = value.as_object().ok_or_else(|| Error::invalid("Codex Catalog JSON must be an object"))?;
        let models_arr = obj
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::invalid("Codex Catalog JSON must contain a models array"))?;
        let mut extra = Map::new();
        for (key, item) in obj {
            if key != "models" {
                extra.insert(key.clone(), item.clone());
            }
        }
        let mut models = Vec::with_capacity(models_arr.len());
        for entry in models_arr {
            models.push(CodexModel::from_codex_entry(entry)?);
        }
        if !models.is_empty() && models.iter().filter(|m| m.is_default).count() == 0 {
            if let Some(slug) = default_slug {
                if let Some(matched) = models.iter_mut().find(|m| m.slug == slug) {
                    matched.is_default = true;
                }
            }
            if models.iter().filter(|m| m.is_default).count() == 0 {
                models[0].is_default = true;
            }
        }
        let catalog = Self { models, extra };
        catalog.validate()?;
        Ok(catalog)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningEffortLevel
{
    pub effort: String,
    #[serde(default)]
    pub description: String,
}

impl ReasoningEffortLevel
{
    pub fn new(effort: impl Into<String>, description: impl Into<String>) -> Self
    {
        let effort = effort.into();
        let description = description.into();
        let description = if description.trim().is_empty() {
            default_reasoning_description(&effort).to_owned()
        } else {
            description
        };
        Self { effort, description }
    }

    pub fn with_default_description(effort: impl Into<String>) -> Self
    {
        let effort = effort.into();
        let description = default_reasoning_description(&effort).to_owned();
        Self { effort, description }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TruncationPolicy
{
    #[serde(default = "default_truncation_mode")]
    pub mode: String,
    #[serde(default = "default_truncation_limit")]
    pub limit: u64,
}

impl Default for TruncationPolicy
{
    fn default() -> Self
    {
        Self {
            mode: default_truncation_mode(),
            limit: default_truncation_limit(),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawReasoningEffort
{
    Structured(ReasoningEffortLevel),
    Legacy(String),
}

pub(super) fn deserialize_reasoning_efforts<'de, D>(deserializer: D) -> std::result::Result<Vec<ReasoningEffortLevel>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items = Option::<Vec<RawReasoningEffort>>::deserialize(deserializer)?.unwrap_or_default();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let level = match item {
            RawReasoningEffort::Structured(mut level) => {
                level.effort = level.effort.trim().to_owned();
                if level.description.trim().is_empty() {
                    level.description = default_reasoning_description(&level.effort).to_owned();
                } else {
                    level.description = level.description.trim().to_owned();
                }
                level
            }
            RawReasoningEffort::Legacy(effort) => ReasoningEffortLevel::with_default_description(effort.trim()),
        };
        out.push(level);
    }
    Ok(out)
}

pub fn validate_catalog_json(value: &Value) -> Result<()>
{
    let bytes = serde_json::to_vec(value).map_err(|error| Error::invalid(format!("invalid Codex Catalog JSON: {error}")))?;
    CodexCatalog::from_codex_json(&bytes, None).map(|_| ())
}
