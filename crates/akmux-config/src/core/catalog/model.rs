use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use super::defaults::{common_codex_model_defaults, default_effective_percent, default_input_modalities, default_reasoning_description, default_reasoning_effort};
use super::{deserialize_reasoning_efforts, ReasoningEffortLevel, TruncationPolicy, INPUT_MODALITIES, REASONING_EFFORTS, TRUNCATION_MODES, VERBOSITY_LEVELS};
use crate::core::error::{Error, Result};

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
        let default_reasoning_effort = obj
            .get("default_reasoning_level")
            .or_else(|| obj.get("default_reasoning_effort"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| supported_reasoning_efforts.first().map(|l| l.effort.clone()))
            .unwrap_or_else(|| "medium".to_owned());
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
