use std::fs;

use akmux_protocol::*;
use serde_json::Value;

use super::antigravity::read_agy_global_model_config_with_models;
use super::antigravity_parse::fallback_antigravity_models;
use super::codex::discover_codex_models;
use super::*;

#[test]
fn lists_models_and_slash_commands_with_enabled_skills_and_workspace_shortcuts()
{
    let dir = tempfile::tempdir().unwrap();
    let skills = vec![SkillEntryDto {
        id: "tdd".into(),
        name: "tdd".into(),
        description: "Test-driven development".into(),
        path: "/tmp/tdd".into(),
        scope: SkillScope::SharedGlobal,
        read_only: false,
        owner_agent: None,
        enabled_for_agents: vec![AgentKind::Pi, AgentKind::Codex],
        validation_warnings: vec![],
    }];

    let pi_cmds = list_slash_commands(AgentKind::Pi, &skills, dir.path(), None);
    assert!(pi_cmds.iter().any(|c| c.name == "skill:tdd" && c.source == SlashCommandSource::Skill));
    assert!(pi_cmds.iter().any(|c| c.name == "compact" && c.source == SlashCommandSource::AgentBuiltin));
    assert!(pi_cmds.iter().any(|c| c.name == "files" && c.source == SlashCommandSource::Workspace));

    let agy_cmds = list_slash_commands(AgentKind::Antigravity, &skills, dir.path(), None);
    assert!(
        !agy_cmds.iter().any(|c| c.name == "tdd" || c.name == "skill:tdd"),
        "disabled skill for agy must be excluded"
    );

    let pi_models = list_agent_models(AgentKind::Pi, dir.path(), &[]);
    assert!(!pi_models.is_empty());
}

#[test]
fn codex_custom_model_catalog_json_overrides_official_models_cache()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_dir = dir.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(
        codex_dir.join("models_cache.json"),
        r#"{"models":[{"slug":"official-gpt-5","display_name":"Official GPT-5"}]}"#,
    )
    .unwrap();
    fs::write(
        codex_dir.join("custom_catalog.json"),
        r#"{"models":[{"slug":"relay-pro","display_name":"Relay Pro","context_window":256000,"supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}]}]}"#,
    )
    .unwrap();
    let catalog_path_toml = serde_json::to_string(&codex_dir.join("custom_catalog.json").to_string_lossy()).unwrap();
    fs::write(
        codex_dir.join("config.toml"),
        format!(
            "model_provider = \"akmux\"\nmodel = \"relay-pro\"\nmodel_reasoning_effort = \"high\"\nmodel_catalog_json = {catalog_path_toml}\n\n[model_providers.akmux]\nname = \"My Gateway\"\n"
        ),
    )
    .unwrap();

    let models = discover_codex_models(dir.path(), &[]);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "relay-pro");
    assert_eq!(models[0].provider.as_deref(), Some("My Gateway"));
    assert!(models[0].is_default);
    assert_eq!(models[0].default_thinking.as_deref(), Some("high"));

    let agy_parsed = parse_agy_models_output(
        "Fetching available models...\n\
         \r⠋ Loading...\rgemini-4-neon-high            Gemini Neon (High)\n\
         gemini-4-neon-xhigh           Gemini Neon (XHigh)\n\
         gemini-4-neon-medium          Gemini Neon (Medium)\n\
         gemini-4-neon-low             Gemini Neon (Low)\n\
         gemini-pro-orchestrator-neon  Orchestrator (Neon)\n\
         gemini-pro-orchestrator       Orchestrator (Carbon)\n\
         claude-opus-5-5-medium        Claude Opus 5.5 (Medium)\n\
         claude-opus-5-5-high          Claude Opus 5.5 (High)\n",
    );
    assert_eq!(agy_parsed.len(), 3, "two orchestrator rows must collapse into ONE Orchestrator entry");
    assert_eq!(agy_parsed[0].id, "gemini-4-neon");
    assert_eq!(agy_parsed[0].display_name, "Gemini Neon");
    assert_eq!(agy_parsed[0].supported_thinking_levels, vec!["low", "medium", "high", "xhigh"]);
    assert_eq!(agy_parsed[0].thinking_model_ids.get("xhigh").map(String::as_str), Some("gemini-4-neon-xhigh"));
    assert_eq!(agy_parsed[1].id, "claude-opus-5-5");
    assert_eq!(agy_parsed[1].context_window, Some(200_000));
    assert_eq!(agy_parsed[2].id, "orchestrator");
    assert!(agy_parsed[2].is_orchestrator);
    assert_eq!(
        resolve_agy_native_model_id(dir.path(), Some("gemini-4-neon"), Some("xhigh")).as_deref(),
        Some("gemini-4-neon-xhigh")
    );
}

#[test]
fn codex_supports_six_reasoning_tiers_plus_persistent_and_agy_settings_roundtrip()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_dir = dir.path().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(
        codex_dir.join("models_cache.json"),
        r#"{"models":[{"slug":"gpt-6.2-sol","display_name":"GPT-6.2-Sol","default_reasoning_level":"medium","supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"},{"effort":"high"},{"effort":"xhigh"},{"effort":"max"},{"effort":"ultra"}]}]}"#,
    )
    .unwrap();
    let models = discover_codex_models(dir.path(), &[]);
    assert_eq!(models[0].supported_thinking_levels, vec!["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);

    // Verify Antigravity settings.json matching & atomic roundtrip preserving unrelated keys
    let agy_dir = dir.path().join(".gemini/antigravity-cli");
    fs::create_dir_all(&agy_dir).unwrap();
    fs::write(
        agy_dir.join("settings.json"),
        r#"{"theme":"dark","model":"Gemini Neon (XHigh)","orchestrator":{"planner":"Gemini 4 Neon (High)","executor":"Gemini 4 Hydrogen (Medium)"}}"#,
    )
    .unwrap();
    let fallback = fallback_antigravity_models();
    let cfg = read_agy_global_model_config_with_models(&agy_dir, &fallback);
    assert_eq!(cfg.model.as_deref(), Some("gemini-4-neon"));
    assert_eq!(cfg.reasoning_effort.as_deref(), Some("xhigh"));
    assert_eq!(cfg.orchestrator.as_ref().map(|o| o.planner.as_str()), Some("gemini-4-neon-high"));
    assert_eq!(cfg.orchestrator.as_ref().map(|o| o.executor.as_str()), Some("gemini-4-hydrogen-medium"));

    // Verify nested `"model"` object preserves sibling fields (`P0-1`)
    fs::write(agy_dir.join("settings.json"), r#"{"theme":"dark","model":{"name":"Gemini Neon (High)","customFlag":true}}"#).unwrap();
    let updated = write_agy_global_model_config(dir.path(), "orchestrator", None, Some("gemini-4-carbon-high"), Some("gemini-4-hydrogen-medium")).unwrap();
    assert_eq!(updated.model.as_deref(), Some("orchestrator"));
    let persisted: Value = serde_json::from_str(&fs::read_to_string(agy_dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(persisted.pointer("/theme").and_then(Value::as_str), Some("dark"));
    assert_eq!(persisted.pointer("/model/customFlag").and_then(Value::as_bool), Some(true));
    assert_eq!(
        resolve_agy_native_model_id(dir.path(), Some("orchestrator"), None).as_deref(),
        Some("gemini-pro-orchestrator-carbon")
    );

    // Verify corrupt settings.json refuses to overwrite (`P0-1`)
    fs::write(agy_dir.join("settings.json"), "{ invalid json").unwrap();
    let err = write_agy_global_model_config(dir.path(), "gemini-4-neon", Some("high"), None, None).unwrap_err();
    assert!(err.message.contains("refusing to overwrite"));
    assert_eq!(fs::read_to_string(agy_dir.join("settings.json")).unwrap(), "{ invalid json");
}
