use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use crate::core::error::{Error, Result};

const BASE_INSTRUCTIONS: &str = r#"You are Codex, a coding agent. You and the user share a workspace and collaborate until their software task is genuinely complete.

Work directly in the repository when the user asks for implementation. Inspect relevant code before editing, preserve unrelated user changes, and prefer small, maintainable changes that follow the project's existing conventions. Use available tools to search, edit, build, test, and diagnose. Never claim a command succeeded unless it was actually run successfully.

Keep the user informed with concise progress updates while working. Lead the final response with the outcome, mention important files and verification, and clearly disclose anything that could not be completed. For reviews, prioritize concrete bugs, regressions, security risks, and missing tests. Be careful with credentials and destructive operations, and request approval when an action could cause material data loss or exceed the user's stated scope."#;

const REASONING_EFFORTS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
const INPUT_MODALITIES: [&str; 2] = ["text", "image"];
const VERBOSITY_LEVELS: [&str; 3] = ["low", "medium", "high"];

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
        Ok(json!({
            "models": self.models.iter().map(CodexModel::to_codex_entry).collect::<Vec<_>>()
        }))
    }

    /// Parses either Codex's native `model_catalog_json` format or Akmux's
    /// internal `CodexCatalog` representation.
    pub fn from_codex_json(bytes: &[u8], default_slug: Option<&str>) -> Result<Self>
    {
        let value: Value = serde_json::from_slice(bytes).map_err(|error| Error::invalid(format!("invalid Codex Catalog JSON: {error}")))?;
        if let Ok(internal) = serde_json::from_value::<CodexCatalog>(value.clone()) {
            if internal.validate().is_ok() {
                return Ok(internal);
            }
        }
        let models_arr = value
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::invalid("Codex Catalog JSON must contain a models array"))?;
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
        let catalog = Self { models, extra: Map::new() };
        catalog.validate()?;
        Ok(catalog)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodexModel
{
    pub slug: String,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    pub context_window: u64,
    #[serde(default)]
    pub max_context_window: Option<u64>,
    #[serde(default = "default_effective_percent")]
    pub effective_context_window_percent: u8,
    #[serde(default = "default_reasoning_effort")]
    pub default_reasoning_effort: String,
    #[serde(default)]
    pub supported_reasoning_efforts: Vec<String>,
    #[serde(default = "default_input_modalities")]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub supports_parallel_tool_calls: bool,
    #[serde(default)]
    pub support_verbosity: bool,
    #[serde(default)]
    pub default_verbosity: Option<String>,
    #[serde(default)]
    pub supports_search_tool: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl CodexModel
{
    pub fn validate(&self) -> Result<()>
    {
        if self.slug.trim().is_empty() {
            return Err(Error::invalid("Codex model slug must not be empty"));
        }
        if self.slug.chars().any(char::is_whitespace) {
            return Err(Error::invalid(format!("Codex model slug {} must not contain whitespace", self.slug)));
        }
        if self.display_name.trim().is_empty() {
            return Err(Error::invalid(format!("Codex model {} has no display name", self.slug)));
        }
        if self.context_window == 0 {
            return Err(Error::invalid(format!("Codex model {} must have a positive context window", self.slug)));
        }
        if let Some(max) = self.max_context_window {
            if max < self.context_window {
                return Err(Error::invalid(format!("Codex model {} max_context_window is smaller than context_window", self.slug)));
            }
        }
        if !(1..=100).contains(&self.effective_context_window_percent) {
            return Err(Error::invalid(format!(
                "Codex model {} effective_context_window_percent must be between 1 and 100",
                self.slug
            )));
        }
        if self.default_reasoning_effort.trim().is_empty() {
            return Err(Error::invalid(format!("Codex model {} has no default reasoning effort", self.slug)));
        }
        if !REASONING_EFFORTS.contains(&self.default_reasoning_effort.as_str()) {
            return Err(Error::invalid(format!(
                "Codex model {} has unknown reasoning effort {}",
                self.slug, self.default_reasoning_effort
            )));
        }
        let mut seen_efforts = BTreeSet::new();
        for effort in &self.supported_reasoning_efforts {
            if !REASONING_EFFORTS.contains(&effort.as_str()) {
                return Err(Error::invalid(format!("Codex model {} has unknown supported reasoning effort {}", self.slug, effort)));
            }
            if !seen_efforts.insert(effort.as_str()) {
                return Err(Error::invalid(format!("Codex model {} has duplicate supported reasoning effort {}", self.slug, effort)));
            }
        }
        if !self.supported_reasoning_efforts.is_empty() && !self.supported_reasoning_efforts.contains(&self.default_reasoning_effort) {
            return Err(Error::invalid(format!("Codex model {} default reasoning effort is not in the supported list", self.slug)));
        }
        if self.input_modalities.is_empty() {
            return Err(Error::invalid(format!("Codex model {} must support at least one input modality", self.slug)));
        }
        let mut seen_modalities = BTreeSet::new();
        for modality in &self.input_modalities {
            if !INPUT_MODALITIES.contains(&modality.as_str()) {
                return Err(Error::invalid(format!("Codex model {} has unknown input modality {}", self.slug, modality)));
            }
            if !seen_modalities.insert(modality.as_str()) {
                return Err(Error::invalid(format!("Codex model {} has duplicate input modality {}", self.slug, modality)));
            }
        }
        if let Some(verbosity) = &self.default_verbosity {
            if !self.support_verbosity {
                return Err(Error::invalid(format!(
                    "Codex model {} cannot specify default_verbosity when support_verbosity is false",
                    self.slug
                )));
            }
            if !VERBOSITY_LEVELS.contains(&verbosity.as_str()) {
                return Err(Error::invalid(format!("Codex model {} has unknown default verbosity {}", self.slug, verbosity)));
            }
        }
        Ok(())
    }

    pub fn from_codex_entry(entry: &Value) -> Result<Self>
    {
        let obj = entry.as_object().ok_or_else(|| Error::invalid("Codex Catalog model entry must be an object"))?;
        let slug = obj
            .get("slug")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::invalid("Codex Catalog model entry is missing slug"))?
            .to_owned();
        let display_name = obj
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&slug)
            .to_owned();
        let description = obj.get("description").and_then(Value::as_str).unwrap_or_default().to_owned();
        let context_window = obj.get("context_window").and_then(Value::as_u64).unwrap_or(128_000);
        let max_context_window = obj.get("max_context_window").and_then(Value::as_u64);
        let effective_context_window_percent = obj
            .get("effective_context_window_percent")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(100);
        let default_reasoning_effort = obj
            .get("default_reasoning_level")
            .or_else(|| obj.get("default_reasoning_effort"))
            .and_then(Value::as_str)
            .unwrap_or("medium")
            .to_owned();
        let mut supported_reasoning_efforts = Vec::new();
        if let Some(levels) = obj
            .get("supported_reasoning_levels")
            .or_else(|| obj.get("supported_reasoning_efforts"))
            .and_then(Value::as_array)
        {
            for item in levels {
                let effort = item.as_str().or_else(|| item.get("effort").and_then(Value::as_str));
                if let Some(effort) = effort {
                    if !supported_reasoning_efforts.iter().any(|existing| existing == effort) {
                        supported_reasoning_efforts.push(effort.to_owned());
                    }
                }
            }
        }
        let mut input_modalities = Vec::new();
        if let Some(items) = obj.get("input_modalities").and_then(Value::as_array) {
            for item in items {
                if let Some(modality) = item.as_str() {
                    if !input_modalities.iter().any(|existing| existing == modality) {
                        input_modalities.push(modality.to_owned());
                    }
                }
            }
        }
        if input_modalities.is_empty() {
            input_modalities = default_input_modalities();
        }
        let supports_parallel_tool_calls = obj.get("supports_parallel_tool_calls").and_then(Value::as_bool).unwrap_or(false);
        let support_verbosity = obj.get("support_verbosity").and_then(Value::as_bool).unwrap_or(false);
        let default_verbosity = if support_verbosity {
            obj.get("default_verbosity").and_then(Value::as_str).map(ToOwned::to_owned)
        } else {
            None
        };
        let supports_search_tool = obj.get("supports_search_tool").and_then(Value::as_bool).unwrap_or(false);
        let is_default = obj.get("is_default").and_then(Value::as_bool).unwrap_or(false);

        Ok(Self {
            slug,
            display_name,
            description,
            context_window,
            max_context_window,
            effective_context_window_percent,
            default_reasoning_effort,
            supported_reasoning_efforts,
            input_modalities,
            supports_parallel_tool_calls,
            support_verbosity,
            default_verbosity,
            supports_search_tool,
            is_default,
            extra: Map::new(),
        })
    }

    pub fn to_codex_entry(&self) -> Value
    {
        let efforts = self
            .supported_reasoning_efforts
            .iter()
            .map(|effort| {
                json!({
                    "effort": effort,
                    "description": reasoning_description(effort),
                })
            })
            .collect::<Vec<_>>();
        let supports_images = self.input_modalities.iter().any(|item| item == "image");

        json!({
            "slug": self.slug,
            "display_name": self.display_name,
            "description": if self.description.trim().is_empty() {
                "Third-party Responses API model."
            } else {
                self.description.as_str()
            },
            "default_reasoning_level": self.default_reasoning_effort,
            "supported_reasoning_levels": efforts,
            "shell_type": "shell_command",
            "visibility": "list",
            "supported_in_api": true,
            "priority": 1,
            "availability_nux": null,
            "upgrade": null,
            "include_skills_usage_instructions": false,
            "default_reasoning_summary": "none",
            "support_verbosity": self.support_verbosity,
            "default_verbosity": if self.support_verbosity {
                Value::String(
                    self.default_verbosity
                        .clone()
                        .unwrap_or_else(|| "low".to_owned()),
                )
            } else {
                Value::Null
            },
            "apply_patch_tool_type": "freeform",
            "web_search_tool_type": "text",
            "truncation_policy": { "mode": "tokens", "limit": 10000 },
            "supports_parallel_tool_calls": self.supports_parallel_tool_calls,
            "supports_image_detail_original": supports_images,
            "context_window": self.context_window,
            "max_context_window": self.max_context_window.unwrap_or(self.context_window),
            "comp_hash": "3000",
            "effective_context_window_percent": self.effective_context_window_percent,
            "experimental_supported_tools": [],
            "input_modalities": self.input_modalities,
            "supports_search_tool": self.supports_search_tool,
            "use_responses_lite": false,
            "tool_mode": null,
            "multi_agent_version": "v2",
            "model_messages": null,
            "base_instructions": BASE_INSTRUCTIONS,
        })
    }
}

fn default_effective_percent() -> u8
{
    100
}

fn default_reasoning_effort() -> String
{
    "medium".to_owned()
}

fn default_input_modalities() -> Vec<String>
{
    vec!["text".to_owned()]
}

fn reasoning_description(effort: &str) -> &'static str
{
    match effort {
        "none" => "No additional reasoning",
        "minimal" => "Minimal reasoning for the fastest responses",
        "low" => "Fast responses with lighter reasoning",
        "medium" => "Balances speed and reasoning depth",
        "high" => "Greater reasoning depth for complex tasks",
        "xhigh" => "Extra high reasoning depth for complex tasks",
        "max" => "Maximum reasoning depth for the hardest tasks",
        "ultra" => "Maximum reasoning with automatic task delegation",
        _ => "Model reasoning effort",
    }
}

pub fn validate_catalog_json(value: &Value) -> Result<()>
{
    if let Ok(catalog) = serde_json::from_value::<CodexCatalog>(value.clone()) {
        return catalog.validate();
    }
    let bytes = serde_json::to_vec(value).map_err(|error| Error::invalid(format!("invalid Codex Catalog JSON: {error}")))?;
    CodexCatalog::from_codex_json(&bytes, None).map(|_| ())
}

#[cfg(test)]
mod tests
{
    use super::*;

    fn model(slug: &str, is_default: bool) -> CodexModel
    {
        CodexModel {
            slug: slug.to_owned(),
            display_name: slug.to_owned(),
            description: String::new(),
            context_window: 128000,
            max_context_window: Some(200000),
            effective_context_window_percent: 90,
            default_reasoning_effort: "medium".to_owned(),
            supported_reasoning_efforts: vec!["medium".to_owned(), "high".to_owned()],
            input_modalities: vec!["text".to_owned()],
            supports_parallel_tool_calls: true,
            support_verbosity: false,
            default_verbosity: None,
            supports_search_tool: false,
            is_default,
            extra: Default::default(),
        }
    }

    #[test]
    fn requires_exactly_one_default_model()
    {
        let catalog = CodexCatalog {
            models: vec![model("a", true), model("b", true)],
            extra: Default::default(),
        };
        assert!(catalog.validate().is_err());
        let catalog = CodexCatalog {
            models: vec![model("a", false), model("b", false)],
            extra: Default::default(),
        };
        assert!(catalog.validate().is_err());
    }

    #[test]
    fn rejects_duplicate_slugs_and_bad_windows()
    {
        let catalog = CodexCatalog {
            models: vec![model("same", true), model("same", false)],
            extra: Default::default(),
        };
        assert!(catalog.validate().is_err());
        let mut bad = model("bad", true);
        bad.max_context_window = Some(1000);
        let catalog = CodexCatalog {
            models: vec![bad],
            extra: Default::default(),
        };
        assert!(catalog.validate().is_err());
    }

    #[test]
    fn generated_catalog_uses_codex_level_keys()
    {
        let catalog = CodexCatalog {
            models: vec![model("custom", true)],
            extra: Default::default(),
        };
        let json = catalog.to_codex_json().unwrap();
        let entry = &json["models"][0];
        assert_eq!(entry["slug"], "custom");
        assert_eq!(entry["default_reasoning_level"], "medium");
        assert_eq!(entry["supported_reasoning_levels"][0]["effort"], "medium");
        assert_eq!(entry["input_modalities"][0], "text");
    }
}
