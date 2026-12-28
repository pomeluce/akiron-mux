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
