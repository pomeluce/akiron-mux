use serde_json::{json, Map, Value};

const BASE_INSTRUCTIONS: &str = r#"You are Codex, a coding agent. You and the user share a workspace and collaborate until their software task is genuinely complete.

Work directly in the repository when the user asks for implementation. Inspect relevant code before editing, preserve unrelated user changes, and prefer small, maintainable changes that follow the project's existing conventions. Use available tools to search, edit, build, test, and diagnose. Never claim a command succeeded unless it was actually run successfully.

Keep the user informed with concise progress updates while working. Lead the final response with the outcome, mention important files and verification, and clearly disclose anything that could not be completed. For reviews, prioritize concrete bugs, regressions, security risks, and missing tests. Be careful with credentials and destructive operations, and request approval when an action could cause material data loss or exceed the user's stated scope."#;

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

pub(super) fn default_effective_percent() -> u8
{
    100
}

pub(super) fn default_reasoning_effort() -> String
{
    "medium".to_owned()
}

pub(super) fn default_input_modalities() -> Vec<String>
{
    vec!["text".to_owned()]
}

pub(super) fn default_truncation_mode() -> String
{
    "tokens".to_owned()
}

pub(super) fn default_truncation_limit() -> u64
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
