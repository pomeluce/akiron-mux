use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use crate::core::error::{Error, Result};

const BASE_INSTRUCTIONS: &str = r#"You are Codex, a coding agent. You and the user share a workspace and collaborate until their software task is genuinely complete.

Work directly in the repository when the user asks for implementation. Inspect relevant code before editing, preserve unrelated user changes, and prefer small, maintainable changes that follow the project's existing conventions. Use available tools to search, edit, build, test, and diagnose. Never claim a command succeeded unless it was actually run successfully.

Keep the user informed with concise progress updates while working. Lead the final response with the outcome, mention important files and verification, and clearly disclose anything that could not be completed. For reviews, prioritize concrete bugs, regressions, security risks, and missing tests. Be careful with credentials and destructive operations, and request approval when an action could cause material data loss or exceed the user's stated scope."#;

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

fn deserialize_reasoning_efforts<'de, D>(deserializer: D) -> std::result::Result<Vec<ReasoningEffortLevel>, D::Error>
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
    #[serde(default = "default_reasoning_effort", alias = "default_reasoning_level")]
    pub default_reasoning_effort: String,
    #[serde(default, alias = "supported_reasoning_levels", deserialize_with = "deserialize_reasoning_efforts")]
    pub supported_reasoning_efforts: Vec<ReasoningEffortLevel>,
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
    pub truncation_policy: TruncationPolicy,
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
        for level in &self.supported_reasoning_efforts {
            if !REASONING_EFFORTS.contains(&level.effort.as_str()) {
                return Err(Error::invalid(format!("Codex model {} has unknown supported reasoning effort {}", self.slug, level.effort)));
            }
            if !seen_efforts.insert(level.effort.as_str()) {
                return Err(Error::invalid(format!(
                    "Codex model {} has duplicate supported reasoning effort {}",
                    self.slug, level.effort
                )));
            }
        }
        if !self.supported_reasoning_efforts.is_empty() && !self.supported_reasoning_efforts.iter().any(|level| level.effort == self.default_reasoning_effort) {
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
        if !TRUNCATION_MODES.contains(&self.truncation_policy.mode.as_str()) {
            return Err(Error::invalid(format!(
                "Codex model {} has unsupported truncation_policy mode {}",
                self.slug, self.truncation_policy.mode
            )));
        }
        if self.truncation_policy.limit == 0 {
            return Err(Error::invalid(format!("Codex model {} truncation_policy limit must be positive", self.slug)));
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
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("medium")
            .to_owned();
        let mut supported_reasoning_efforts: Vec<ReasoningEffortLevel> = Vec::new();
        if let Some(levels) = obj
            .get("supported_reasoning_levels")
            .or_else(|| obj.get("supported_reasoning_efforts"))
            .and_then(Value::as_array)
        {
            for item in levels {
                let parsed = if let Some(effort) = item.as_str() {
                    Some(ReasoningEffortLevel::with_default_description(effort.trim()))
                } else if let Some(effort) = item.get("effort").and_then(Value::as_str) {
                    let description = item.get("description").and_then(Value::as_str).unwrap_or_default().trim();
                    Some(ReasoningEffortLevel::new(effort.trim(), description))
                } else {
                    None
                };
                if let Some(level) = parsed {
                    if !level.effort.is_empty() && !supported_reasoning_efforts.iter().any(|existing| existing.effort == level.effort) {
                        supported_reasoning_efforts.push(level);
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
        let truncation_policy = obj
            .get("truncation_policy")
            .and_then(Value::as_object)
            .map(|policy| TruncationPolicy {
                mode: policy.get("mode").and_then(Value::as_str).unwrap_or("tokens").to_owned(),
                limit: policy.get("limit").and_then(Value::as_u64).unwrap_or(10_000),
            })
            .unwrap_or_default();
        let is_default = obj.get("is_default").and_then(Value::as_bool).unwrap_or(false);

        let supports_images = input_modalities.iter().any(|item| item == "image");
        let common_defaults = common_codex_model_defaults(0, supports_images);
        let mut extra = Map::new();
        for (key, value) in obj {
            if is_managed_or_auto_model_key(key) {
                continue;
            }
            if common_defaults.get(key) == Some(value) {
                continue;
            }
            extra.insert(key.clone(), value.clone());
        }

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
            truncation_policy,
            is_default,
            extra,
        })
    }

    pub fn to_codex_entry(&self) -> Value
    {
        self.to_codex_entry_with_priority(if self.is_default { 0 } else { 1 })
    }

    pub fn to_codex_entry_with_priority(&self, priority: usize) -> Value
    {
        let efforts = self
            .supported_reasoning_efforts
            .iter()
            .map(|level| {
                let description = if level.description.trim().is_empty() {
                    default_reasoning_description(&level.effort).to_owned()
                } else {
                    level.description.clone()
                };
                json!({
                    "effort": level.effort,
                    "description": description,
                })
            })
            .collect::<Vec<_>>();
        let supports_images = self.input_modalities.iter().any(|item| item == "image");

        let mut obj = common_codex_model_defaults(priority, supports_images);
        for (key, value) in &self.extra {
            if matches!(key.as_str(), "is_default" | "default_reasoning_effort" | "supported_reasoning_efforts") {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }

        obj.insert("slug".to_owned(), json!(self.slug));
        obj.insert("display_name".to_owned(), json!(self.display_name));
        obj.insert(
            "description".to_owned(),
            json!(if self.description.trim().is_empty() {
                "Third-party Responses API model."
            } else {
                self.description.as_str()
            }),
        );
        obj.insert("default_reasoning_level".to_owned(), json!(self.default_reasoning_effort));
        obj.insert("supported_reasoning_levels".to_owned(), Value::Array(efforts));
        obj.insert("support_verbosity".to_owned(), json!(self.support_verbosity));
        obj.insert(
            "default_verbosity".to_owned(),
            if self.support_verbosity {
                Value::String(self.default_verbosity.clone().unwrap_or_else(|| "low".to_owned()))
            } else {
                Value::Null
            },
        );
        obj.insert("truncation_policy".to_owned(), json!(self.truncation_policy));
        obj.insert("supports_parallel_tool_calls".to_owned(), json!(self.supports_parallel_tool_calls));
        obj.insert("supports_image_detail_original".to_owned(), json!(supports_images));
        obj.insert("context_window".to_owned(), json!(self.context_window));
        obj.insert("max_context_window".to_owned(), json!(self.max_context_window.unwrap_or(self.context_window)));
        obj.insert("effective_context_window_percent".to_owned(), json!(self.effective_context_window_percent));
        obj.insert("input_modalities".to_owned(), json!(self.input_modalities));
        obj.insert("supports_search_tool".to_owned(), json!(self.supports_search_tool));

        Value::Object(obj)
    }
}

fn is_managed_or_auto_model_key(key: &str) -> bool
{
    matches!(
        key,
        "slug"
            | "display_name"
            | "description"
            | "context_window"
            | "max_context_window"
            | "effective_context_window_percent"
            | "default_reasoning_level"
            | "default_reasoning_effort"
            | "supported_reasoning_levels"
            | "supported_reasoning_efforts"
            | "input_modalities"
            | "supports_parallel_tool_calls"
            | "support_verbosity"
            | "default_verbosity"
            | "supports_search_tool"
            | "truncation_policy"
            | "is_default"
            | "priority"
            | "supports_image_detail_original"
    )
}

/// Shared OpenAI Codex `ModelInfo` defaults that are identical across most
/// providers and therefore extracted out of per-model form fields.
pub fn common_codex_model_defaults(priority: usize, supports_images: bool) -> Map<String, Value>
{
    let mut obj = Map::new();
    obj.insert("shell_type".to_owned(), json!("shell_command"));
    obj.insert("visibility".to_owned(), json!("list"));
    obj.insert("supported_in_api".to_owned(), json!(true));
    obj.insert("priority".to_owned(), json!(priority));
    obj.insert("availability_nux".to_owned(), Value::Null);
    obj.insert("upgrade".to_owned(), Value::Null);
    obj.insert("prefer_websockets".to_owned(), json!(false));
    obj.insert("apply_patch_tool_type".to_owned(), json!("freeform"));
    obj.insert("web_search_tool_type".to_owned(), json!("text"));
    obj.insert("supports_image_detail_original".to_owned(), json!(supports_images));
    obj.insert("supports_reasoning_summaries".to_owned(), json!(true));
    obj.insert("default_reasoning_summary".to_owned(), json!("none"));
    obj.insert("reasoning_summary_format".to_owned(), json!("experimental"));
    obj.insert("experimental_supported_tools".to_owned(), json!([]));
    obj.insert("include_skills_usage_instructions".to_owned(), json!(false));
    obj.insert("use_responses_lite".to_owned(), json!(false));
    obj.insert("tool_mode".to_owned(), Value::Null);
    obj.insert("multi_agent_version".to_owned(), json!("v2"));
    obj.insert("comp_hash".to_owned(), json!("3000"));
    obj.insert("auto_compact_token_limit".to_owned(), Value::Null);
    obj.insert("auto_review_model_override".to_owned(), Value::Null);
    obj.insert("default_service_tier".to_owned(), Value::Null);
    obj.insert("model_messages".to_owned(), Value::Null);
    obj.insert("base_instructions".to_owned(), json!(BASE_INSTRUCTIONS));
    obj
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

fn default_truncation_mode() -> String
{
    "tokens".to_owned()
}

fn default_truncation_limit() -> u64
{
    10_000
}

pub fn default_reasoning_description(effort: &str) -> &'static str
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
            supported_reasoning_efforts: vec![
                ReasoningEffortLevel::new("medium", "Balances speed and reasoning depth"),
                ReasoningEffortLevel::new("high", "Custom deep reasoning"),
            ],
            input_modalities: vec!["text".to_owned()],
            supports_parallel_tool_calls: true,
            support_verbosity: false,
            default_verbosity: None,
            supports_search_tool: false,
            truncation_policy: TruncationPolicy::default(),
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
    fn generated_catalog_uses_codex_level_keys_and_common_defaults()
    {
        let mut primary = model("custom", true);
        primary.input_modalities = vec!["text".to_owned(), "image".to_owned(), "audio".to_owned()];
        primary.truncation_policy = TruncationPolicy {
            mode: "bytes".to_owned(),
            limit: 16384,
        };
        let secondary = model("secondary", false);
        let catalog = CodexCatalog {
            models: vec![primary, secondary],
            extra: Default::default(),
        };
        let json = catalog.to_codex_json().unwrap();
        let entry = &json["models"][0];
        assert_eq!(entry["slug"], "custom");
        assert_eq!(entry["priority"], 0);
        assert_eq!(json["models"][1]["priority"], 1);
        assert_eq!(entry["default_reasoning_level"], "medium");
        assert_eq!(entry["supported_reasoning_levels"][0]["effort"], "medium");
        assert_eq!(entry["supported_reasoning_levels"][1]["description"], "Custom deep reasoning");
        assert_eq!(entry["input_modalities"], json!(["text", "image", "audio"]));
        assert_eq!(entry["supports_image_detail_original"], true);
        assert_eq!(entry["truncation_policy"], json!({ "mode": "bytes", "limit": 16384 }));
        assert_eq!(entry["supports_reasoning_summaries"], true);
        assert_eq!(entry["prefer_websockets"], false);
        assert_eq!(entry["shell_type"], "shell_command");
    }

    #[test]
    fn deserializes_legacy_string_reasoning_efforts_and_serializes_structured()
    {
        let legacy = json!({
            "models": [{
                "slug": "legacy-model",
                "display_name": "Legacy",
                "context_window": 128000,
                "default_reasoning_effort": "high",
                "supported_reasoning_efforts": ["low", "high"],
                "input_modalities": ["text", "audio"],
                "is_default": true
            }]
        });
        let catalog: CodexCatalog = serde_json::from_value(legacy).unwrap();
        catalog.validate().unwrap();
        assert_eq!(catalog.models[0].supported_reasoning_efforts.len(), 2);
        assert_eq!(catalog.models[0].supported_reasoning_efforts[0].effort, "low");
        assert!(!catalog.models[0].supported_reasoning_efforts[0].description.is_empty());
        assert_eq!(catalog.models[0].truncation_policy, TruncationPolicy::default());

        let serialized = serde_json::to_value(&catalog).unwrap();
        assert_eq!(serialized["models"][0]["supported_reasoning_efforts"][1]["effort"], "high");
        assert!(serialized["models"][0]["supported_reasoning_efforts"][1]["description"].is_string());
    }

    #[test]
    fn parses_deepseek_and_zai_style_codex_catalogs_and_strips_common_defaults()
    {
        let deepseek_like = br#"{
            "models": [{
                "slug": "deepseek-flash",
                "prefer_websockets": false,
                "support_verbosity": true,
                "default_verbosity": "low",
                "apply_patch_tool_type": "freeform",
                "web_search_tool_type": "text",
                "input_modalities": ["text", "image"],
                "supports_image_detail_original": true,
                "truncation_policy": { "mode": "tokens", "limit": 10000 },
                "supports_parallel_tool_calls": true,
                "multi_agent_version": "v2",
                "context_window": 1048576,
                "max_context_window": 1048576,
                "effective_context_window_percent": 95,
                "display_name": "DeepSeek-Flash",
                "description": "Agentic coding model.",
                "default_reasoning_level": "high",
                "supported_reasoning_levels": [
                    { "effort": "high", "description": "Extra high reasoning depth for complex problems" },
                    { "effort": "max", "description": "Maximum reasoning depth for the hardest problems" }
                ],
                "shell_type": "shell_command",
                "visibility": "list",
                "minimal_client_version": "0.164.0",
                "supported_in_api": true,
                "supports_search_tool": true,
                "supports_reasoning_summaries": true,
                "base_instructions": "Custom instructions"
            }]
        }"#;
        let ds = CodexCatalog::from_codex_json(deepseek_like, None).unwrap();
        assert_eq!(ds.models[0].supported_reasoning_efforts[0].description, "Extra high reasoning depth for complex problems");
        assert!(!ds.models[0].extra.contains_key("prefer_websockets"));
        assert!(!ds.models[0].extra.contains_key("shell_type"));
        assert_eq!(ds.models[0].extra.get("minimal_client_version").and_then(Value::as_str), Some("0.164.0"));
        assert_eq!(ds.models[0].extra.get("base_instructions").and_then(Value::as_str), Some("Custom instructions"));

        let zai_like = br#"{
            "models": [
                {
                    "slug": "glm-5.4",
                    "display_name": "glm-5.4",
                    "description": "Flagship",
                    "default_reasoning_level": "max",
                    "supported_reasoning_levels": [
                        { "effort": "low", "description": "Light reasoning" },
                        { "effort": "max", "description": "Deep reasoning" }
                    ],
                    "supports_reasoning_summaries": true,
                    "support_verbosity": false,
                    "truncation_policy": { "mode": "bytes", "limit": 10000 },
                    "context_window": 1048576,
                    "max_context_window": 1048576,
                    "effective_context_window_percent": 95,
                    "supports_parallel_tool_calls": true,
                    "input_modalities": ["text", "image", "audio"]
                },
                {
                    "slug": "glm-5-turbo",
                    "display_name": "glm-5-turbo",
                    "description": "Turbo",
                    "default_reasoning_level": "max",
                    "supported_reasoning_levels": [],
                    "truncation_policy": { "mode": "bytes", "limit": 10000 },
                    "context_window": 204800,
                    "max_context_window": 204800,
                    "effective_context_window_percent": 95,
                    "supports_parallel_tool_calls": true,
                    "input_modalities": ["text"]
                }
            ]
        }"#;
        let zai = CodexCatalog::from_codex_json(zai_like, None).unwrap();
        assert_eq!(zai.models[0].input_modalities, vec!["text", "image", "audio"]);
        assert_eq!(zai.models[0].truncation_policy.mode, "bytes");
        assert_eq!(zai.models[0].supported_reasoning_efforts[0].description, "Light reasoning");
        assert!(zai.models[1].supported_reasoning_efforts.is_empty());
        let rendered = zai.to_codex_json().unwrap();
        assert_eq!(rendered["models"][0]["supported_reasoning_levels"][0]["description"], "Light reasoning");
        assert_eq!(rendered["models"][0]["truncation_policy"]["mode"], "bytes");
        assert_eq!(rendered["models"][1]["supported_reasoning_levels"], json!([]));
    }
}
