use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use akmux_core::core::apply::ApplyOptions;
use akmux_core::core::backup::BACKUP_KEY_REFERENCE;
use akmux_core::core::catalog::{CodexCatalog, CodexModel, ReasoningEffortLevel, TruncationPolicy};
use akmux_core::core::command::{CommandOutput, CommandRunner, CommandSpec};
use akmux_core::core::config::ConfigStore;
use akmux_core::core::credentials::{CredentialError, CredentialStore, MemoryCredentialStore, SecretString};
use akmux_core::core::model::{
    AntigravityProfile, AppConfig, CapabilityState, ClaudeProfile, CodexProfile, ProfileMode, SyncState, Target, TargetKind, TargetStatus, ToolDetection, ToolId, WireProtocol,
};
use akmux_core::core::service::{blank_profile, AkmuxService};
use akmux_core::core::Error;
use akmux_core::targets::io::{MemoryTargetIo, TargetIo};
use akmux_core::targets::paths::TargetPaths;

#[derive(Debug)]
struct SuccessRunner;

impl CommandRunner for SuccessRunner
{
    fn run(&self, _spec: &CommandSpec) -> Result<CommandOutput, akmux_core::core::command::CommandError>
    {
        Ok(CommandOutput {
            status: Some(0),
            stdout: String::new(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
            stderr_bytes: Vec::new(),
            truncated: false,
        })
    }
}

struct Harness
{
    _dir: tempfile::TempDir,
    service: AkmuxService,
    io: Arc<MemoryTargetIo>,
    config: AppConfig,
    target: Target,
}

impl Harness
{
    fn new(tool_version: &str) -> Self
    {
        Self::with_kind(TargetKind::Native, tool_version)
    }

    fn with_kind(kind: TargetKind, tool_version: &str) -> Self
    {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let config_root = dir.path().join("config");
        let target = test_target(&home, kind, tool_version);
        let mut config = AppConfig::default();
        config.targets.push(target.clone());
        let io = Arc::new(MemoryTargetIo::new());
        let credentials = Arc::new(MemoryCredentialStore::new());
        let service = AkmuxService::new(ConfigStore::new(config_root), credentials, io.clone(), Arc::new(SuccessRunner));
        Self {
            _dir: dir,
            service,
            io,
            config,
            target,
        }
    }

    fn paths(&self) -> TargetPaths
    {
        TargetPaths::new(&self.target)
    }

    fn read(&self, path: &Path) -> String
    {
        String::from_utf8(self.io.read(path).unwrap().unwrap()).unwrap()
    }

    fn write(&self, path: &Path, contents: &str)
    {
        self.io.write_atomic(path, contents.as_bytes(), true).unwrap();
    }

    fn add_profile(&mut self, tool: ToolId, name: &str, mode: ProfileMode, setup: impl FnOnce(&mut akmux_core::core::model::Profile)) -> String
    {
        let mut profile = blank_profile(tool, name, mode);
        setup(&mut profile);
        let profile = self.service.save_profile(&mut self.config, &self.target.id, tool, profile, true).unwrap();
        profile.id
    }

    fn set_secret(&self, tool: ToolId, profile_id: &str, secret: &str)
    {
        self.service.set_secret(&self.config, &self.target.id, tool, profile_id, secret).unwrap();
    }

    fn apply(&mut self, tool: ToolId, profile_id: &str, options: ApplyOptions) -> akmux_core::core::apply::ApplyOutcome
    {
        self.service.apply_profile(&mut self.config, &self.target.id, tool, profile_id, options).unwrap()
    }

    fn status(&self, tool: ToolId) -> akmux_core::core::service::ToolStatus
    {
        self.service.status(&self.config, &self.target.id, tool).unwrap()
    }
}

fn test_target(home: &Path, kind: TargetKind, version: &str) -> Target
{
    let mut detections = BTreeMap::new();
    for tool in ToolId::ALL {
        detections.insert(
            tool.key().to_owned(),
            ToolDetection {
                tool,
                installed: true,
                version: Some(version.to_owned()),
                executable: Some(format!("/usr/bin/{}", tool.key())),
                below_minimum: false,
                minimum_version: None,
                capability: CapabilityState::Supported,
                reason: None,
                config_paths: Vec::new(),
                warnings: Vec::new(),
                probe_notes: Vec::new(),
                checked_at: None,
                extra: Default::default(),
            },
        );
    }
    Target {
        id: "native:local".to_owned(),
        kind,
        display_name: "Test target".to_owned(),
        distribution: if kind == TargetKind::Wsl { Some("Ubuntu".to_owned()) } else { None },
        user: Some("dev".to_owned()),
        home: home.to_string_lossy().into_owned(),
        os: Some("linux".to_owned()),
        arch: Some("x86_64".to_owned()),
        status: TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections,
        install_id: None,
        extra: Default::default(),
    }
}

fn antigravity_profile(url: &str, wire: WireProtocol) -> impl FnOnce(&mut akmux_core::core::model::Profile) + '_
{
    move |profile| {
        profile.antigravity = Some(AntigravityProfile {
            url: url.to_owned(),
            wire_protocol: wire,
            extra: Default::default(),
        });
    }
}

fn codex_profile(base_url: &str, catalog: Option<CodexCatalog>) -> impl FnOnce(&mut akmux_core::core::model::Profile) + '_
{
    move |profile| {
        profile.codex = Some(CodexProfile {
            base_url: base_url.to_owned(),
            catalog,
            extra: Default::default(),
        });
    }
}

fn claude_profile<'a>(base_url: &'a str, model: Option<&'a str>) -> impl FnOnce(&mut akmux_core::core::model::Profile) + 'a
{
    move |profile| {
        profile.claude = Some(ClaudeProfile {
            base_url: base_url.to_owned(),
            model: model.map(ToOwned::to_owned),
            opus_model: None,
            sonnet_model: Some(String::new()),
            haiku_model: None,
            fable_model: None,
            subagent_model: None,
            extra: Default::default(),
        });
    }
}

fn catalog() -> CodexCatalog
{
    CodexCatalog {
        models: vec![
            CodexModel {
                slug: "custom-model".to_owned(),
                display_name: "Custom Model".to_owned(),
                description: "test".to_owned(),
                context_window: 128000,
                max_context_window: Some(200000),
                effective_context_window_percent: 90,
                default_reasoning_effort: "medium".to_owned(),
                supported_reasoning_efforts: vec![
                    ReasoningEffortLevel::with_default_description("low"),
                    ReasoningEffortLevel::with_default_description("medium"),
                ],
                input_modalities: vec!["text".to_owned(), "image".to_owned()],
                supports_parallel_tool_calls: true,
                support_verbosity: true,
                default_verbosity: Some("medium".to_owned()),
                supports_search_tool: true,
                truncation_policy: TruncationPolicy::default(),
                is_default: true,
                extra: Default::default(),
            },
            CodexModel {
                slug: "second-model".to_owned(),
                display_name: "Second Model".to_owned(),
                description: String::new(),
                context_window: 32000,
                max_context_window: None,
                effective_context_window_percent: 100,
                default_reasoning_effort: "low".to_owned(),
                supported_reasoning_efforts: vec![ReasoningEffortLevel::with_default_description("low")],
                input_modalities: vec!["text".to_owned()],
                supports_parallel_tool_calls: false,
                support_verbosity: false,
                default_verbosity: None,
                supports_search_tool: false,
                truncation_policy: TruncationPolicy::default(),
                is_default: false,
                extra: Default::default(),
            },
        ],
        extra: Default::default(),
    }
}

#[test]
fn antigravity_third_party_preserves_unknown_and_official_clears_managed()
{
    let mut harness = Harness::new("1.10.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    harness.write(
        &settings_path,
        r#"{
  "theme": "dark",
  "mcpServers": {"keep": {}},
  "gateway": {"customHeaders": {"x-extra": "yes"}}
}"#,
    );
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Gateway",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Openai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-antigravity-secret-123456");

    let outcome = harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());
    assert_eq!(outcome.applied.profile_id, profile_id);
    assert!(outcome.backup.is_some());

    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["gateway"]["enabled"], true);
    assert_eq!(settings["gateway"]["url"], "https://gateway.example");
    assert_eq!(settings["gateway"]["wireProtocol"], "openai");
    assert_eq!(settings["gateway"]["apiKey"], "sk-antigravity-secret-123456");
    assert_eq!(settings["gateway"]["customHeaders"]["x-extra"], "yes");
    assert_eq!(settings["theme"], "dark");
    assert_eq!(settings["mcpServers"]["keep"], serde_json::json!({}));

    let config_json = std::fs::read_to_string(harness.service.config_path()).unwrap();
    assert!(!config_json.contains("sk-antigravity-secret-123456"));
    assert_eq!(harness.status(ToolId::Antigravity).sync, SyncState::InSync);

    let backups = harness.service.backup_list(&harness.target.id, ToolId::Antigravity).unwrap();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].contains_secrets);
    let meta = std::fs::read_to_string(
        harness
            .service
            .store()
            .backups_dir()
            .join(&backups[0].id)
            .join(akmux_core::core::model::slug(&harness.target.id))
            .join("antigravity")
            .join("meta.json"),
    )
    .unwrap();
    assert!(!meta.contains("sk-antigravity-secret-123456"));

    let official_id = harness.add_profile(ToolId::Antigravity, "Official", ProfileMode::Official, |_| {});
    harness.apply(ToolId::Antigravity, &official_id, ApplyOptions::default());
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert!(settings["gateway"].get("enabled").is_none());
    assert!(settings["gateway"].get("url").is_none());
    assert!(settings["gateway"].get("apiKey").is_none());
    assert!(settings["gateway"].get("wireProtocol").is_none());
    assert_eq!(settings["gateway"]["customHeaders"]["x-extra"], "yes");
    assert_eq!(settings["theme"], "dark");
}

#[test]
fn codex_third_party_catalog_then_official_restores_auth()
{
    let mut harness = Harness::new("0.80.0");
    let config_path = harness.paths().codex_config.host.clone();
    let auth_path = harness.paths().codex_auth.host.clone();
    let catalog_path = harness.paths().codex_catalog.host.clone();
    harness.write(
        &config_path,
        r#"# keep this comment
model = "gpt-5"
model_provider = "other"

[model_providers.other]
name = "Other"
base_url = "https://other.example/v1"

[unknown]
key = "value"
"#,
    );
    harness.write(
        &auth_path,
        r#"{"tokens":{"access_token":"official-access","refresh_token":"official-refresh"},"last_refresh":"2026-01-01T00:00:00Z"}"#,
    );

    let profile_id = harness.add_profile(
        ToolId::Codex,
        "Custom",
        ProfileMode::ThirdParty,
        codex_profile("https://provider.example/v1", Some(catalog())),
    );
    harness.set_secret(ToolId::Codex, &profile_id, "sk-codex-secret-123456");

    let outcome = harness.apply(ToolId::Codex, &profile_id, ApplyOptions::default());
    assert!(outcome.applied.official_auth_backup_id.is_some());

    let config = harness.read(&config_path);
    assert!(config.contains("# keep this comment"));
    assert!(config.contains("model_provider = \"akmux\""));
    assert!(config.contains("name = \"Custom\""));
    assert!(!config.contains("Akmux Provider"));
    assert!(config.contains("[model_providers.other]"));
    assert!(config.contains("[unknown]"));
    assert!(config.contains("model = \"custom-model\""));
    let doc: toml_edit::DocumentMut = config.parse().unwrap();
    assert_eq!(doc["model_catalog_json"].as_str(), Some(catalog_path.to_string_lossy().as_ref()));
    assert!(harness.io.exists(&catalog_path));
    assert_eq!(harness.status(ToolId::Codex).sync, SyncState::InSync);

    let mut renamed = harness.config.target(&harness.target.id).unwrap().tool(ToolId::Codex).profile(&profile_id).unwrap().clone();
    renamed.name = "My Codex Gateway".to_owned();
    harness.service.save_profile(&mut harness.config, &harness.target.id, ToolId::Codex, renamed, true).unwrap();
    assert!(matches!(harness.status(ToolId::Codex).sync, SyncState::OutOfSync { .. }));
    harness.apply(ToolId::Codex, &profile_id, ApplyOptions::default());
    let config = harness.read(&config_path);
    assert!(config.contains("name = \"My Codex Gateway\""));
    assert_eq!(harness.status(ToolId::Codex).sync, SyncState::InSync);

    let catalog_json: serde_json::Value = serde_json::from_str(&harness.read(&catalog_path)).unwrap();
    assert_eq!(catalog_json["models"][0]["slug"], "custom-model");

    let auth: serde_json::Value = serde_json::from_str(&harness.read(&auth_path)).unwrap();
    assert_eq!(auth["OPENAI_API_KEY"], "sk-codex-secret-123456");
    assert!(!std::fs::read_to_string(harness.service.config_path()).unwrap().contains("sk-codex-secret-123456"));

    let official_id = harness.add_profile(ToolId::Codex, "Official", ProfileMode::Official, |_| {});
    harness.apply(ToolId::Codex, &official_id, ApplyOptions::default());
    let config = harness.read(&config_path);
    assert!(config.contains("model_provider = \"akmux\""));
    assert!(config.contains("https://chatgpt.com/backend-api/codex"));
    assert!(!config.contains("model_catalog_json"));
    assert!(!harness.io.exists(&catalog_path));
    assert!(config.contains("[model_providers.other]"));
    assert!(config.contains("[unknown]"));
    let auth: serde_json::Value = serde_json::from_str(&harness.read(&auth_path)).unwrap();
    assert_eq!(auth["tokens"]["access_token"], "official-access");
}

#[test]
fn claude_optional_models_and_official_cleanup()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    harness.write(&settings_path, r#"{"env":{"KEEP_ME":"yes","ANTHROPIC_MODEL":"old"},"theme":"dark"}"#);
    let profile_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Provider",
        ProfileMode::ThirdParty,
        claude_profile("https://claude-provider.example", Some("claude-custom")),
    );
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-secret-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());

    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], "https://claude-provider.example");
    assert_eq!(settings["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-claude-secret-123456");
    assert_eq!(settings["env"]["ANTHROPIC_MODEL"], "claude-custom");
    assert!(settings["env"].get("ANTHROPIC_DEFAULT_OPUS_MODEL").is_none());
    assert!(settings["env"].get("ANTHROPIC_DEFAULT_SONNET_MODEL").is_none());
    assert!(settings["env"].get("CLAUDE_CODE_SUBAGENT_MODEL").is_none());
    assert_eq!(settings["env"]["KEEP_ME"], "yes");
    assert_eq!(settings["theme"], "dark");

    let official_id = harness.add_profile(ToolId::ClaudeCode, "Official", ProfileMode::Official, |_| {});
    harness.apply(ToolId::ClaudeCode, &official_id, ApplyOptions::default());
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    for key in [
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL",
    ] {
        assert!(settings["env"].get(key).is_none(), "{key} should be removed");
    }
    assert_eq!(settings["env"]["KEEP_ME"], "yes");
    assert_eq!(settings["theme"], "dark");
}

#[test]
fn external_changes_are_classified_and_preserved()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let profile_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Provider",
        ProfileMode::ThirdParty,
        claude_profile("https://claude-provider.example", None),
    );
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-secret-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["note"] = serde_json::json!("user note");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::ExternalUnmanagedChange { .. }));
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["note"], "user note");

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["env"]["ANTHROPIC_BASE_URL"] = serde_json::json!("https://changed.example");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::ExternalManagedConflict { .. }));
    let error = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, &profile_id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(error, Error::ExternalConflict { .. }));
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions { force_override: true });
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], "https://claude-provider.example");
    assert_eq!(settings["note"], "user note");
}

#[test]
fn corrupt_native_file_is_never_overwritten()
{
    let mut harness = Harness::new("1.10.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let original = r#"{"gateway": "not-an-object"}"#;
    harness.write(&settings_path, original);
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Gateway",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-antigravity-secret-123456");
    let error = harness
        .service
        .apply_profile(
            &mut harness.config,
            &harness.target.id,
            ToolId::Antigravity,
            &profile_id,
            ApplyOptions { force_override: true },
        )
        .unwrap_err();
    assert!(matches!(error, Error::CorruptNativeFile { .. }));
    assert_eq!(harness.read(&settings_path), original);
}

#[test]
fn failed_write_rolls_back_all_files()
{
    let mut harness = Harness::new("0.80.0");
    let config_path = harness.paths().codex_config.host.clone();
    let auth_path = harness.paths().codex_auth.host.clone();
    let catalog_path = harness.paths().codex_catalog.host.clone();
    let original_config = "model_provider = \"other\"\n";
    harness.write(&config_path, original_config);
    harness.write(&auth_path, r#"{"tokens":{"access_token":"official"}}"#);

    let profile_id = harness.add_profile(
        ToolId::Codex,
        "Custom",
        ProfileMode::ThirdParty,
        codex_profile("https://provider.example/v1", Some(catalog())),
    );
    harness.set_secret(ToolId::Codex, &profile_id, "sk-codex-secret-123456");
    harness.io.fail_next_write(&auth_path);

    let error = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Codex, &profile_id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(error, Error::RolledBack { .. }), "{error}");
    assert_eq!(harness.read(&config_path), original_config);
    assert!(!harness.io.exists(&catalog_path));
    let auth: serde_json::Value = serde_json::from_str(&harness.read(&auth_path)).unwrap();
    assert_eq!(auth["tokens"]["access_token"], "official");
}

#[test]
fn wsl_target_references_wsl_visible_catalog_path()
{
    let mut harness = Harness::with_kind(TargetKind::Wsl, "0.80.0");
    harness.target.home = "/home/dev".to_owned();
    harness.config.targets[0].home = "/home/dev".to_owned();
    let paths = TargetPaths::new(&harness.target);
    let profile_id = harness.add_profile(
        ToolId::Codex,
        "Custom",
        ProfileMode::ThirdParty,
        codex_profile("https://provider.example/v1", Some(catalog())),
    );
    harness.set_secret(ToolId::Codex, &profile_id, "sk-codex-secret-123456");
    harness.apply(ToolId::Codex, &profile_id, ApplyOptions::default());
    let config = String::from_utf8(harness.io.read(&paths.codex_config.host).unwrap().unwrap()).unwrap();
    assert!(config.contains("/home/dev/.codex/akmux/models.json"));
    assert!(harness.io.exists(&paths.codex_catalog.host));
}

#[test]
fn import_preview_and_confirm_store_secret_without_exposing_it()
{
    let mut harness = Harness::new("1.10.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    harness.write(
        &settings_path,
        r#"{"gateway":{"enabled":true,"url":"https://imported.example","apiKey":"sk-imported-secret-123456","wireProtocol":"genai"}}"#,
    );
    let preview = harness.service.import_preview(&harness.config, &harness.target.id, ToolId::Antigravity).unwrap();
    assert_eq!(preview.mode, ProfileMode::ThirdParty);
    assert!(preview.has_secret);
    assert!(!format!("{preview:?}").contains("sk-imported-secret-123456"));
    assert!(!preview.fields.values().any(|value| value.contains("sk-imported-secret")));

    let imported = harness
        .service
        .import_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, "Imported", true)
        .unwrap();
    harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, &imported.id, ApplyOptions::default())
        .unwrap();
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["gateway"]["url"], "https://imported.example");
    assert_eq!(settings["gateway"]["apiKey"], "sk-imported-secret-123456");
}

#[test]
fn two_targets_do_not_share_native_files_or_secrets()
{
    let dir = tempfile::tempdir().unwrap();
    let home_a = dir.path().join("a");
    let home_b = dir.path().join("b");
    let mut config = AppConfig::default();
    let mut target_a = test_target(&home_a, TargetKind::Native, "2.0.0");
    target_a.id = "native:a".to_owned();
    target_a.display_name = "A".to_owned();
    let mut target_b = test_target(&home_b, TargetKind::Native, "2.0.0");
    target_b.id = "native:b".to_owned();
    target_b.display_name = "B".to_owned();
    config.targets.push(target_a);
    config.targets.push(target_b);

    let io = Arc::new(MemoryTargetIo::new());
    let service = AkmuxService::new(
        ConfigStore::new(dir.path().join("config")),
        Arc::new(MemoryCredentialStore::new()),
        io.clone(),
        Arc::new(SuccessRunner),
    );

    let mut profile_a = blank_profile(ToolId::ClaudeCode, "A provider", ProfileMode::ThirdParty);
    profile_a.claude = Some(ClaudeProfile {
        base_url: "https://a.example".to_owned(),
        model: None,
        opus_model: None,
        sonnet_model: None,
        haiku_model: None,
        fable_model: None,
        subagent_model: None,
        extra: Default::default(),
    });
    let profile_a = service.save_profile(&mut config, "native:a", ToolId::ClaudeCode, profile_a, true).unwrap();
    service.set_secret(&config, "native:a", ToolId::ClaudeCode, &profile_a.id, "sk-target-a-123456").unwrap();

    let mut profile_b = blank_profile(ToolId::ClaudeCode, "B provider", ProfileMode::ThirdParty);
    profile_b.claude = Some(ClaudeProfile {
        base_url: "https://b.example".to_owned(),
        model: None,
        opus_model: None,
        sonnet_model: None,
        haiku_model: None,
        fable_model: None,
        subagent_model: None,
        extra: Default::default(),
    });
    let profile_b = service.save_profile(&mut config, "native:b", ToolId::ClaudeCode, profile_b, true).unwrap();
    service.set_secret(&config, "native:b", ToolId::ClaudeCode, &profile_b.id, "sk-target-b-123456").unwrap();

    service
        .apply_profile(&mut config, "native:a", ToolId::ClaudeCode, &profile_a.id, ApplyOptions::default())
        .unwrap();
    service
        .apply_profile(&mut config, "native:b", ToolId::ClaudeCode, &profile_b.id, ApplyOptions::default())
        .unwrap();

    let a_path = TargetPaths::new(&config.targets[0]).claude_settings.host;
    let b_path = TargetPaths::new(&config.targets[1]).claude_settings.host;
    let a_settings: serde_json::Value = serde_json::from_str(&String::from_utf8(io.read(&a_path).unwrap().unwrap()).unwrap()).unwrap();
    let b_settings: serde_json::Value = serde_json::from_str(&String::from_utf8(io.read(&b_path).unwrap().unwrap()).unwrap()).unwrap();
    assert_eq!(a_settings["env"]["ANTHROPIC_BASE_URL"], "https://a.example");
    assert_eq!(a_settings["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-target-a-123456");
    assert_eq!(b_settings["env"]["ANTHROPIC_BASE_URL"], "https://b.example");
    assert_eq!(b_settings["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-target-b-123456");
}

#[test]
fn restore_backup_reverts_native_file_and_records_sentinel()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let original = r#"{"env":{"KEEP_ME":"yes"},"theme":"dark"}"#;
    harness.write(&settings_path, original);
    let profile_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Provider",
        ProfileMode::ThirdParty,
        claude_profile("https://claude-provider.example", Some("custom-model")),
    );
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-secret-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());

    let backups = harness.service.backup_list(&harness.target.id, ToolId::ClaudeCode).unwrap();
    assert_eq!(backups.len(), 1);
    let restored = harness
        .service
        .restore_backup(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, &backups[0].id)
        .unwrap();
    assert_eq!(restored.backup_id, backups[0].id);
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["env"]["KEEP_ME"], "yes");
    assert!(settings["env"].get("ANTHROPIC_BASE_URL").is_none());
    let applied = harness.config.target(&harness.target.id).unwrap().tool(ToolId::ClaudeCode).applied.as_ref().unwrap();
    assert!(applied.profile_id.starts_with("restored:"));
    assert_eq!(harness.status(ToolId::ClaudeCode).sync.label_key(), "sync.out_of_sync");
}

#[test]
fn diagnostics_export_contains_no_secret_or_key_material()
{
    let mut harness = Harness::new("1.10.0");
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Gateway",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-diagnostics-secret-123456");
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());

    let path = harness.service.export_diagnostics(&harness.config).unwrap();
    let report = std::fs::read_to_string(&path).unwrap();
    assert!(!report.contains("sk-diagnostics-secret-123456"));
    assert!(!report.contains("\"apiKey\""));
    assert!(report.contains("gateway.example"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn external_key_change_is_a_managed_conflict()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let profile_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Provider",
        ProfileMode::ThirdParty,
        claude_profile("https://claude-provider.example", None),
    );
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-secret-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["env"]["ANTHROPIC_AUTH_TOKEN"] = serde_json::json!("sk-changed-externally-123456");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::ExternalManagedConflict { .. }));
    let error = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, &profile_id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(error, Error::ExternalConflict { .. }));
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions { force_override: true });
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-claude-secret-123456");
}

#[test]
fn editing_active_profile_or_key_transitions_in_sync_to_out_of_sync()
{
    let mut harness = Harness::new("2.0.0");
    let profile_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Provider",
        ProfileMode::ThirdParty,
        claude_profile("https://one.example", Some("sonnet-1")),
    );
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-first-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::ClaudeCode).sync, SyncState::InSync);

    let mut edited = harness
        .config
        .target(&harness.target.id)
        .unwrap()
        .tool(ToolId::ClaudeCode)
        .profile(&profile_id)
        .unwrap()
        .clone();
    edited.claude.as_mut().unwrap().base_url = "https://two.example".to_owned();
    harness
        .service
        .save_profile(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, edited, true)
        .unwrap();
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::OutOfSync { .. }));

    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::ClaudeCode).sync, SyncState::InSync);

    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-second-123456");
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::OutOfSync { .. }));
}

#[test]
fn switching_profiles_does_not_mask_external_managed_conflict()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let p1 = harness.add_profile(ToolId::ClaudeCode, "One", ProfileMode::ThirdParty, claude_profile("https://one.example", None));
    harness.set_secret(ToolId::ClaudeCode, &p1, "sk-one-123456");
    harness.apply(ToolId::ClaudeCode, &p1, ApplyOptions::default());

    let p2 = harness.add_profile(ToolId::ClaudeCode, "Two", ProfileMode::ThirdParty, claude_profile("https://two.example", None));
    harness.set_secret(ToolId::ClaudeCode, &p2, "sk-two-123456");

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["env"]["ANTHROPIC_BASE_URL"] = serde_json::json!("https://tampered.example");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());

    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::ExternalManagedConflict { .. }));
    let err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, &p2, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(err, Error::ExternalConflict { .. }));
}

#[test]
fn corrupt_native_file_always_returns_corrupt_even_with_force_override()
{
    let mut harness = Harness::new("1.10.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let original = "{ invalid json !!!";
    harness.write(&settings_path, original);
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Gateway",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-antigravity-secret-123456");
    let err = harness
        .service
        .apply_profile(
            &mut harness.config,
            &harness.target.id,
            ToolId::Antigravity,
            &profile_id,
            ApplyOptions { force_override: true },
        )
        .unwrap_err();
    assert!(matches!(err, Error::CorruptNativeFile { .. }), "got {err}");
    assert_eq!(harness.read(&settings_path), original);
}

#[test]
fn antigravity_unsupported_capability_blocks_third_party_but_allows_official()
{
    let mut harness = Harness::new("1.10.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    harness.write(
        &settings_path,
        r#"{"gateway":{"enabled":true,"url":"https://old.example","apiKey":"sk-old-123456","wireProtocol":"genai"}}"#,
    );
    harness.config.target_mut(&harness.target.id).unwrap().detections.get_mut("antigravity").unwrap().capability = CapabilityState::Unsupported;

    let third_party = harness.add_profile(
        ToolId::Antigravity,
        "Gateway",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &third_party, "sk-antigravity-secret-123456");
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::Unsupported { .. }));
    let err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, &third_party, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(err, Error::Unsupported { .. }));

    let official = harness.add_profile(ToolId::Antigravity, "Official", ProfileMode::Official, |_| {});
    harness.apply(ToolId::Antigravity, &official, ApplyOptions::default());
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert!(settings.get("gateway").is_none());
}

#[test]
fn codex_official_detects_subsequent_external_auth_key_as_conflict()
{
    let mut harness = Harness::new("0.80.0");
    let auth_path = harness.paths().codex_auth.host.clone();
    let official_id = harness.add_profile(ToolId::Codex, "Official", ProfileMode::Official, |_| {});
    harness.apply(ToolId::Codex, &official_id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::Codex).sync, SyncState::InSync);

    harness.write(&auth_path, r#"{"OPENAI_API_KEY":"sk-injected-externally-123456"}"#);
    assert!(matches!(harness.status(ToolId::Codex).sync, SyncState::ExternalManagedConflict { .. }));
}

#[test]
fn restore_backup_rejects_tampered_original_path()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    harness.write(&settings_path, r#"{"env":{}}"#);
    let profile_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Provider",
        ProfileMode::ThirdParty,
        claude_profile("https://claude-provider.example", None),
    );
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-secret-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());

    let backups = harness.service.backup_list(&harness.target.id, ToolId::ClaudeCode).unwrap();
    let meta_path = harness
        .service
        .store()
        .backups_dir()
        .join(&backups[0].id)
        .join(akmux_core::core::model::slug(&harness.target.id))
        .join("claude_code")
        .join("meta.json");
    let mut record: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
    record["files"][0]["original_path"] = serde_json::json!("/etc/passwd");
    std::fs::write(&meta_path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();

    let err = harness
        .service
        .restore_backup(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, &backups[0].id)
        .unwrap_err();
    assert!(matches!(err, Error::BackupMismatch(_)), "got {err}");
}

#[test]
fn diagnostics_export_redacts_username_in_codex_catalog_path()
{
    let mut harness = Harness::new("0.80.0");
    let alice_home = harness._dir.path().join("home").join("Users").join("alice");
    // Use a /home/alice path style on target so redact_user_segments applies.
    harness.config.targets[0].home = "/home/alice".to_owned();
    harness.target.home = "/home/alice".to_owned();
    let _ = alice_home;
    let profile_id = harness.add_profile(
        ToolId::Codex,
        "Custom",
        ProfileMode::ThirdParty,
        codex_profile("https://provider.example/v1", Some(catalog())),
    );
    harness.set_secret(ToolId::Codex, &profile_id, "sk-codex-secret-123456");
    harness.apply(ToolId::Codex, &profile_id, ApplyOptions::default());

    let path = harness.service.export_diagnostics(&harness.config).unwrap();
    let report = std::fs::read_to_string(&path).unwrap();
    assert!(!report.contains("/home/alice"), "username leaked into diagnostics: {report}");
    assert!(!report.contains("sk-codex-secret-123456"));
}

#[test]
fn ui_settings_backwards_compatible_and_roundtrips()
{
    use akmux_core::core::model::{LinuxTitlebarStyle, ThemeModePreference, UiSettings};

    let legacy: UiSettings = serde_json::from_str(r#"{"language":"en","reduce_transparency":true}"#).unwrap();
    assert_eq!(legacy.language, akmux_core::core::model::Language::English);
    assert!(legacy.reduce_transparency);
    assert!(!legacy.reduce_motion);
    assert_eq!(legacy.theme, ThemeModePreference::System);
    assert_eq!(legacy.linux_titlebar, LinuxTitlebarStyle::Embedded);

    let updated = UiSettings {
        language: akmux_core::core::model::Language::ZhCn,
        theme: ThemeModePreference::Light,
        linux_titlebar: LinuxTitlebarStyle::System,
        reduce_transparency: false,
        reduce_motion: true,
        extra: Default::default(),
    };
    let encoded = serde_json::to_string(&updated).unwrap();
    let decoded: UiSettings = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.theme, ThemeModePreference::Light);
    assert_eq!(decoded.linux_titlebar, LinuxTitlebarStyle::System);
    assert!(decoded.reduce_motion);
}

#[test]
fn claude_fable_model_and_1m_suffix_roundtrip()
{
    use akmux_core::core::model::{compose_claude_model, split_claude_1m_suffix};

    assert_eq!(split_claude_1m_suffix(Some("claude-sonnet-4-5[1m]")), ("claude-sonnet-4-5".to_owned(), true));
    assert_eq!(split_claude_1m_suffix(Some("claude-opus-4-1[1M]")), ("claude-opus-4-1".to_owned(), true));
    assert_eq!(split_claude_1m_suffix(Some("claude-haiku-4-5")), ("claude-haiku-4-5".to_owned(), false));
    assert_eq!(split_claude_1m_suffix(Some("   ")), (String::new(), false));
    assert_eq!(compose_claude_model("claude-sonnet-4-5", true), Some("claude-sonnet-4-5[1m]".to_owned()));
    assert_eq!(compose_claude_model("claude-sonnet-4-5[1m]", false), Some("claude-sonnet-4-5".to_owned()));
    assert_eq!(compose_claude_model("   ", true), None);

    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let profile_id = harness.add_profile(ToolId::ClaudeCode, "Claude 1M", ProfileMode::ThirdParty, |profile| {
        profile.claude = Some(ClaudeProfile {
            base_url: "https://claude-provider.example".to_owned(),
            model: compose_claude_model("claude-sonnet-4-6", true),
            opus_model: compose_claude_model("claude-opus-4-6", true),
            sonnet_model: compose_claude_model("claude-sonnet-4-6", false),
            haiku_model: compose_claude_model("claude-haiku-4-5", false),
            fable_model: compose_claude_model("claude-fable-1", true),
            subagent_model: compose_claude_model("claude-haiku-4-5", true),
            extra: Default::default(),
        });
    });
    harness.set_secret(ToolId::ClaudeCode, &profile_id, "sk-claude-fable-secret-123456");
    harness.apply(ToolId::ClaudeCode, &profile_id, ApplyOptions::default());

    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["env"]["ANTHROPIC_MODEL"], "claude-sonnet-4-6[1m]");
    assert_eq!(settings["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"], "claude-opus-4-6[1m]");
    assert_eq!(settings["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"], "claude-sonnet-4-6");
    assert_eq!(settings["env"]["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "claude-haiku-4-5");
    assert_eq!(settings["env"]["ANTHROPIC_DEFAULT_FABLE_MODEL"], "claude-fable-1[1m]");
    assert_eq!(settings["env"]["CLAUDE_CODE_SUBAGENT_MODEL"], "claude-haiku-4-5[1m]");
    assert_eq!(harness.status(ToolId::ClaudeCode).sync, SyncState::InSync);

    let preview = harness.service.import_preview(&harness.config, &harness.target.id, ToolId::ClaudeCode).unwrap();
    let imported = preview.claude.unwrap();
    assert_eq!(imported.fable_model.as_deref(), Some("claude-fable-1[1m]"));
    assert_eq!(split_claude_1m_suffix(imported.fable_model.as_deref()), ("claude-fable-1".to_owned(), true));

    let official_id = harness.add_profile(ToolId::ClaudeCode, "Official", ProfileMode::Official, |_| {});
    harness.apply(ToolId::ClaudeCode, &official_id, ApplyOptions::default());
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert!(settings["env"].get("ANTHROPIC_DEFAULT_FABLE_MODEL").is_none());
}

#[test]
fn antigravity_detects_official_login_from_credential_user_scope_and_oauth_token()
{
    use akmux_core::adapters::AuthKind;

    // 1. Linux ~/.config/antigravity/credential-user-scope
    let harness = Harness::new("1.10.0");
    let scope_path = harness.paths().antigravity_settings[0]
        .host
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(".config")
        .join("antigravity")
        .join("credential-user-scope");
    assert_eq!(harness.status(ToolId::Antigravity).auth.unwrap().kind, AuthKind::Missing);
    harness.write(&scope_path, "");
    assert_eq!(harness.status(ToolId::Antigravity).auth.unwrap().kind, AuthKind::Official);

    // 2. Fallback ~/.gemini/antigravity-cli/antigravity-oauth-token
    let harness_token = Harness::new("1.10.0");
    let token_path = Path::new(&harness_token.target.home)
        .join(".gemini")
        .join("antigravity-cli")
        .join("antigravity-oauth-token");
    assert_eq!(harness_token.status(ToolId::Antigravity).auth.unwrap().kind, AuthKind::Missing);
    harness_token.write(&token_path, "");
    assert_eq!(harness_token.status(ToolId::Antigravity).auth.unwrap().kind, AuthKind::Official);

    // 3. macOS ~/Library/Application Support/Antigravity/credential-user-scope
    let mut harness_mac = Harness::new("1.10.0");
    harness_mac.config.targets[0].os = Some("macos".to_owned());
    let mac_scope = Path::new(&harness_mac.target.home)
        .join("Library")
        .join("Application Support")
        .join("Antigravity")
        .join("credential-user-scope");
    harness_mac.write(&mac_scope, "");
    assert_eq!(harness_mac.status(ToolId::Antigravity).auth.unwrap().kind, AuthKind::Official);

    // 4. Windows %APPDATA%/Antigravity/credential-user-scope
    let mut harness_win = Harness::new("1.10.0");
    harness_win.config.targets[0].os = Some("windows".to_owned());
    let win_scope = Path::new(&harness_win.target.home)
        .join("AppData")
        .join("Roaming")
        .join("Antigravity")
        .join("credential-user-scope");
    harness_win.write(&win_scope, "");
    assert_eq!(harness_win.status(ToolId::Antigravity).auth.unwrap().kind, AuthKind::Official);
}

#[test]
fn codex_unmanaged_model_and_catalog_preserved_without_drift_or_deletion()
{
    let mut harness = Harness::new("0.80.0");
    let config_path = harness.paths().codex_config.host.clone();
    let user_config = "model = \"o3\"\nmodel_reasoning_effort = \"high\"\nmodel_catalog_json = \"/home/dev/custom.json\"\n";
    harness.write(&config_path, user_config);

    let tp_no_cat = harness.add_profile(ToolId::Codex, "NoCatalog", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &tp_no_cat, "sk-codex-nocat");
    harness.apply(ToolId::Codex, &tp_no_cat, ApplyOptions::default());

    assert_eq!(harness.status(ToolId::Codex).sync, SyncState::InSync);
    harness.apply(ToolId::Codex, &tp_no_cat, ApplyOptions::default());

    let written = harness.read(&config_path);
    assert!(written.contains("model = \"o3\""));
    assert!(written.contains("model_reasoning_effort = \"high\""));
    assert!(written.contains("model_catalog_json = \"/home/dev/custom.json\""));
}

#[test]
fn codex_official_auth_backup_locked_and_restore_backup_does_not_poison_classification()
{
    let mut harness = Harness::new("0.80.0");
    let auth_path = harness.paths().codex_auth.host.clone();
    let official_json = r#"{"tokens":{"access_token":"official-tok","refresh_token":"ref"}}"#;
    harness.write(&auth_path, official_json);

    let official_id = harness.add_profile(ToolId::Codex, "Official", ProfileMode::Official, |_| {});
    let tp_id = harness.add_profile(ToolId::Codex, "Provider", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &tp_id, "sk-codex-123");

    let outcome = harness.apply(ToolId::Codex, &tp_id, ApplyOptions::default());
    let locked_backup_id = outcome.applied.official_auth_backup_id.clone().expect("official auth backup id recorded");
    let backups = harness.service.backup_list(&harness.target.id, ToolId::Codex).unwrap();
    assert!(backups.iter().find(|b| b.id == locked_backup_id).unwrap().locked);

    // Restoring an old Official backup while currently ThirdParty must not label the pre-restore ThirdParty auth as official_auth.
    let official_backup = backups
        .iter()
        .find(|b| b.files.iter().any(|f| f.classification.as_deref() == Some("official_auth")))
        .unwrap()
        .id
        .clone();
    harness.apply(ToolId::Codex, &tp_id, ApplyOptions::default());
    harness
        .service
        .restore_backup(&mut harness.config, &harness.target.id, ToolId::Codex, &official_backup)
        .unwrap();

    // Switching to ThirdParty again then Official must cleanly restore the genuine official auth.
    harness.apply(ToolId::Codex, &tp_id, ApplyOptions { force_override: true });
    harness.apply(ToolId::Codex, &official_id, ApplyOptions::default());
    assert_eq!(harness.read(&auth_path), official_json);
}

#[test]
fn codex_import_supports_generated_catalog_and_non_akmux_provider()
{
    let mut harness = Harness::new("0.80.0");
    let config_path = harness.paths().codex_config.host.clone();
    let auth_path = harness.paths().codex_auth.host.clone();
    let catalog_path = harness.paths().codex_catalog.host.clone();

    let mut cat = catalog();
    cat.models[0].slug = "custom-model".to_owned();
    let native_catalog = cat.to_codex_json().unwrap();
    harness.write(&catalog_path, &serde_json::to_string_pretty(&native_catalog).unwrap());
    harness.write(
        &config_path,
        "model = \"custom-model\"\nmodel_provider = \"openrouter\"\nmodel_catalog_json = \"models.json\"\n[model_providers.openrouter]\nbase_url = \"https://openrouter.ai/api/v1\"\n",
    );
    harness.write(&auth_path, r#"{"OPENAI_API_KEY":"sk-or-secret"}"#);

    let preview = harness.service.import_preview(&harness.config, &harness.target.id, ToolId::Codex).unwrap();
    assert_eq!(preview.mode, ProfileMode::ThirdParty);
    assert!(preview.has_secret);
    let cdx = preview.codex.as_ref().unwrap();
    assert_eq!(cdx.base_url, "https://openrouter.ai/api/v1");
    assert_eq!(cdx.catalog.as_ref().unwrap().default_model().unwrap().slug, "custom-model");

    let saved = harness.service.import_profile(&mut harness.config, &harness.target.id, ToolId::Codex, "OR", true).unwrap();
    assert_eq!(saved.codex.unwrap().base_url, "https://openrouter.ai/api/v1");
}

#[test]
fn claude_official_cleans_api_key_and_skips_empty_create()
{
    let mut harness = Harness::new("1.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let official_id = harness.add_profile(ToolId::ClaudeCode, "Official", ProfileMode::Official, |_| {});

    // When settings.json does not exist, applying Official must not create an empty {"env":{}} file.
    harness.apply(ToolId::ClaudeCode, &official_id, ApplyOptions::default());
    assert!(!harness.io.exists(&settings_path));

    // Pre-existing ANTHROPIC_API_KEY must be removed by Official apply and replaced cleanly in ThirdParty.
    harness.write(&settings_path, r#"{"env":{"ANTHROPIC_API_KEY":"sk-old-api-key","OTHER":"kept"}}"#);
    harness.apply(ToolId::ClaudeCode, &official_id, ApplyOptions { force_override: true });
    let after_official: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert!(after_official["env"].get("ANTHROPIC_API_KEY").is_none());
    assert_eq!(after_official["env"]["OTHER"], "kept");
}

#[test]
fn diagnostics_export_produces_valid_json_for_wsl_and_windows_paths()
{
    let mut harness = Harness::new("0.80.0");
    let win_profile = harness.add_profile(ToolId::Codex, "WinUser", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &win_profile, "sk-diag-secret-99999");
    let mut wsl_target = harness.target.clone();
    wsl_target.id = "wsl:Ubuntu".to_owned();
    wsl_target.kind = akmux_core::core::model::TargetKind::Wsl;
    wsl_target.home = "/home/wslalice".to_owned();
    wsl_target.set_detection(akmux_core::core::model::ToolDetection {
        tool: ToolId::Antigravity,
        installed: true,
        version: Some("1.10.0".to_owned()),
        executable: Some(r"C:\Users\winbob\AppData\Local\agy.exe".to_owned()),
        below_minimum: false,
        minimum_version: None,
        capability: akmux_core::core::model::CapabilityState::Supported,
        reason: Some(r"C:\Users\winbob\err /home/wslalice failed".to_owned()),
        config_paths: vec!["/home/wslalice/.antigravity/settings.json".to_owned()],
        warnings: vec![],
        probe_notes: vec![],
        checked_at: None,
        extra: Default::default(),
    });
    harness.config.targets.push(wsl_target);

    let exported = harness.service.export_diagnostics(&harness.config).unwrap();
    let contents = std::fs::read_to_string(exported).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&contents).expect("diagnostics export must always be valid JSON");
    assert!(!contents.contains("wslalice"));
    assert!(!contents.contains("winbob"));
    assert!(!contents.contains("sk-diag-secret-99999"));
    assert_eq!(parsed["schema_version"], 1);
}

#[test]
fn service_preserves_in_memory_config_on_save_failure()
{
    let mut harness = Harness::new("0.80.0");
    let codex_config = harness.paths().codex_config.host.clone();
    harness.write(&codex_config, "model_provider = \"original\"\n");
    let id = harness.add_profile(ToolId::Codex, "ThirdParty", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &id, "sk-atomic-save-test");

    // Make the ConfigStore path a symlink so write_atomic_internal refuses it and forces commit failure.
    #[cfg(unix)]
    {
        let cfg_path = harness.service.config_path();
        let _ = std::fs::remove_file(&cfg_path);
        let dummy = cfg_path.parent().unwrap().join("dummy.json");
        std::fs::write(&dummy, b"{}").unwrap();
        std::os::unix::fs::symlink(&dummy, &cfg_path).unwrap();

        let prev_active = harness.config.targets[0].tools.codex.active_profile_id.clone();
        let err = harness.service.set_active_profile(&mut harness.config, &harness.target.id, ToolId::Codex, &id).unwrap_err();
        assert!(matches!(err, Error::ExternallyManaged(_)));
        assert_eq!(harness.config.targets[0].tools.codex.active_profile_id, prev_active);
    }
}

struct FailingCredentialStore;

impl CredentialStore for FailingCredentialStore
{
    fn availability(&self) -> Result<(), CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }

    fn set(&self, _reference: &str, _secret: &str) -> Result<(), CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }

    fn get(&self, _reference: &str) -> Result<Option<SecretString>, CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }

    fn delete(&self, _reference: &str) -> Result<(), CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }
}

struct BackupOnlyFailCredentialStore(MemoryCredentialStore);

impl CredentialStore for BackupOnlyFailCredentialStore
{
    fn availability(&self) -> Result<(), CredentialError>
    {
        Ok(())
    }

    fn set(&self, reference: &str, secret: &str) -> Result<(), CredentialError>
    {
        if reference == BACKUP_KEY_REFERENCE {
            return Err(CredentialError::Unavailable("backup key locked".to_owned()));
        }
        self.0.set(reference, secret)
    }

    fn get(&self, reference: &str) -> Result<Option<SecretString>, CredentialError>
    {
        if reference == BACKUP_KEY_REFERENCE {
            return Err(CredentialError::Unavailable("backup key locked".to_owned()));
        }
        self.0.get(reference)
    }

    fn delete(&self, reference: &str) -> Result<(), CredentialError>
    {
        self.0.delete(reference)
    }
}

#[test]
fn failing_credential_store_aborts_secret_backup_without_modifying_native_files()
{
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let target = test_target(&home, TargetKind::Native, "0.80.0");
    let mut config = AppConfig::default();
    config.targets.push(target.clone());
    let io = Arc::new(MemoryTargetIo::new());
    let fail_service = AkmuxService::new(
        ConfigStore::new(dir.path().join("cfg1")),
        Arc::new(FailingCredentialStore),
        io.clone(),
        Arc::new(SuccessRunner),
    );
    let profile = fail_service
        .save_profile(
            &mut config,
            &target.id,
            ToolId::Codex,
            {
                let mut p = blank_profile(ToolId::Codex, "TP", ProfileMode::ThirdParty);
                codex_profile("https://provider.example/v1", None)(&mut p);
                p
            },
            true,
        )
        .unwrap();
    assert!(matches!(
        fail_service.set_secret(&config, &target.id, ToolId::Codex, &profile.id, "sk-blocked"),
        Err(Error::CredentialStoreUnavailable(_) | Error::Credential(_))
    ));

    // When profile secret is available but the backup key store is unavailable,
    // applying over an existing secret-bearing auth.json must abort without altering files.
    let dir2 = tempfile::tempdir().unwrap();
    let io2 = Arc::new(MemoryTargetIo::new());
    let paths = TargetPaths::new(&target);
    let orig_config = "model = \"o3\"\n";
    let orig_auth = r#"{"tokens":{"access_token":"official-tok"}}"#;
    io2.write_atomic(&paths.codex_config.host, orig_config.as_bytes(), true).unwrap();
    io2.write_atomic(&paths.codex_auth.host, orig_auth.as_bytes(), true).unwrap();

    let mut config2 = AppConfig::default();
    config2.targets.push(target.clone());
    let creds2 = Arc::new(BackupOnlyFailCredentialStore(MemoryCredentialStore::new()));
    let service2 = AkmuxService::new(ConfigStore::new(dir2.path().join("cfg2")), creds2, io2.clone(), Arc::new(SuccessRunner));
    let prof2 = service2
        .save_profile(
            &mut config2,
            &target.id,
            ToolId::Codex,
            {
                let mut p = blank_profile(ToolId::Codex, "TP", ProfileMode::ThirdParty);
                codex_profile("https://provider.example/v1", None)(&mut p);
                p
            },
            true,
        )
        .unwrap();
    service2.set_secret(&config2, &target.id, ToolId::Codex, &prof2.id, "sk-codex-secret").unwrap();
    let err = service2
        .apply_profile(&mut config2, &target.id, ToolId::Codex, &prof2.id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(err, Error::SecretBackupUnavailable(_)));
    assert_eq!(io2.read(&paths.codex_config.host).unwrap().unwrap(), orig_config.as_bytes());
    assert_eq!(io2.read(&paths.codex_auth.host).unwrap().unwrap(), orig_auth.as_bytes());
}

#[test]
fn restore_backup_rolls_back_on_mid_write_failure()
{
    let mut harness = Harness::new("0.80.0");
    let config_path = harness.paths().codex_config.host.clone();
    let auth_path = harness.paths().codex_auth.host.clone();
    harness.write(&config_path, "model = \"orig\"\n");
    harness.write(&auth_path, r#"{"tokens":{"access_token":"orig-tok"}}"#);

    let tp_id = harness.add_profile(ToolId::Codex, "TP", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &tp_id, "sk-live-secret");
    let outcome = harness.apply(ToolId::Codex, &tp_id, ApplyOptions::default());
    let backup = outcome.backup.unwrap();
    let backup_id = backup.id.clone();
    assert!(backup.files.len() >= 2);

    let live_config = harness.read(&config_path);
    let live_auth = harness.read(&auth_path);

    // Fail the second file written during restore so rollback must undo the first write.
    let second_file_path = std::path::PathBuf::from(&backup.files[1].original_path);
    harness.io.fail_next_write(&second_file_path);

    let err = harness
        .service
        .restore_backup(&mut harness.config, &harness.target.id, ToolId::Codex, &backup_id)
        .unwrap_err();
    assert!(matches!(err, Error::RolledBack { .. }), "expected RolledBack, got {err:?}");
    assert_eq!(harness.read(&config_path), live_config);
    assert_eq!(harness.read(&auth_path), live_auth);
}

#[test]
fn preview_profile_redacts_secrets_and_reports_live_drift()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let active_id = harness.add_profile(
        ToolId::ClaudeCode,
        "Active",
        ProfileMode::ThirdParty,
        claude_profile("https://one.example", Some("sonnet-1")),
    );
    harness.set_secret(ToolId::ClaudeCode, &active_id, "sk-secret-preview-12345");
    harness.apply(ToolId::ClaudeCode, &active_id, ApplyOptions::default());

    let next_id = harness.add_profile(ToolId::ClaudeCode, "Next", ProfileMode::ThirdParty, claude_profile("https://two.example", Some("opus-2")));
    harness.set_secret(ToolId::ClaudeCode, &next_id, "sk-other-preview-99999");

    // Mutate a managed field externally to trigger ExternalManagedConflict in live drift.
    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["env"]["ANTHROPIC_BASE_URL"] = serde_json::json!("https://tampered.example");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());

    let preview = harness.service.preview_profile(&harness.config, &harness.target.id, ToolId::ClaudeCode, &next_id).unwrap();
    assert!(matches!(preview.sync, SyncState::ExternalManagedConflict { .. }));
    assert!(!preview.managed_changes.is_empty());
    let debug_repr = format!("{preview:?}");
    assert!(!debug_repr.contains("sk-secret-preview-12345"));
    assert!(!debug_repr.contains("sk-other-preview-99999"));
}

#[test]
fn apply_all_for_target_isolates_per_tool_failures()
{
    let mut harness = Harness::new("2.0.0");
    let codex_id = harness.add_profile(ToolId::Codex, "CodexTP", ProfileMode::ThirdParty, codex_profile("https://codex.example/v1", None));
    harness.set_secret(ToolId::Codex, &codex_id, "sk-codex-isolate-ok");

    // Claude active profile intentionally has no secret so apply_profile fails with MissingCredential.
    harness.add_profile(
        ToolId::ClaudeCode,
        "ClaudeMissingKey",
        ProfileMode::ThirdParty,
        claude_profile("https://claude.example", None),
    );

    let results = harness.service.apply_all_for_target(&mut harness.config, &harness.target.id, ApplyOptions::default());
    let codex_res = results.iter().find(|r| r.tool == ToolId::Codex).unwrap();
    let claude_res = results.iter().find(|r| r.tool == ToolId::ClaudeCode).unwrap();
    assert!(codex_res.result.is_ok());
    assert!(matches!(claude_res.result, Err(Error::MissingCredential(_))));
    assert!(harness.read(&harness.paths().codex_auth.host).contains("sk-codex-isolate-ok"));
}

#[test]
fn delete_profile_cleans_secret_and_marks_live_config_as_drift()
{
    let mut harness = Harness::new("0.80.0");
    let id = harness.add_profile(ToolId::Codex, "ToDelete", ProfileMode::ThirdParty, codex_profile("https://codex.example/v1", None));
    let cred_ref = harness
        .service
        .set_secret(&harness.config, &harness.target.id, ToolId::Codex, &id, "sk-delete-me-secret")
        .unwrap();
    harness.apply(ToolId::Codex, &id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::Codex).sync, SyncState::InSync);

    harness.service.delete_profile(&mut harness.config, &harness.target.id, ToolId::Codex, &id).unwrap();
    assert!(harness.config.targets[0].tools.codex.profiles.is_empty());
    assert!(harness.config.targets[0].tools.codex.active_profile_id.is_none());
    assert!(harness.service.credentials().get(&cred_ref).unwrap().is_none());
    assert!(!matches!(harness.status(ToolId::Codex).sync, SyncState::InSync));
}

#[cfg(unix)]
#[test]
fn apply_profile_rolls_back_native_files_and_keeps_memory_config_on_commit_failure()
{
    let mut harness = Harness::new("0.80.0");
    let config_path = harness.paths().codex_config.host.clone();
    let auth_path = harness.paths().codex_auth.host.clone();
    let orig_config = "model_provider = \"original\"\n";
    let orig_auth = r#"{"tokens":{"access_token":"orig-tok"}}"#;
    harness.write(&config_path, orig_config);
    harness.write(&auth_path, orig_auth);

    let id = harness.add_profile(ToolId::Codex, "CommitFail", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &id, "sk-commit-fail");

    let cfg_path = harness.service.config_path();
    let _ = std::fs::remove_file(&cfg_path);
    let dummy = cfg_path.parent().unwrap().join("dummy.json");
    std::fs::write(&dummy, b"{}").unwrap();
    std::os::unix::fs::symlink(&dummy, &cfg_path).unwrap();

    let prev_applied = harness.config.targets[0].tools.codex.applied.clone();
    let err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Codex, &id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(err, Error::RolledBack { .. }));
    assert!(err.to_string().contains("saving Akmux state failed"));
    assert_eq!(harness.read(&config_path), orig_config);
    assert_eq!(harness.read(&auth_path), orig_auth);
    assert_eq!(
        serde_json::to_string(&harness.config.targets[0].tools.codex.applied).unwrap(),
        serde_json::to_string(&prev_applied).unwrap()
    );
}

#[test]
fn native_missing_status_when_previously_applied_file_is_deleted()
{
    let mut harness = Harness::new("2.0.0");
    let settings_path = harness.paths().claude_settings.host.clone();
    let id = harness.add_profile(ToolId::ClaudeCode, "Claude", ProfileMode::ThirdParty, claude_profile("https://claude.example", None));
    harness.set_secret(ToolId::ClaudeCode, &id, "sk-claude-missing");
    harness.apply(ToolId::ClaudeCode, &id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::ClaudeCode).sync, SyncState::InSync);

    harness.io.remove(&settings_path).unwrap();
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::NativeMissing { .. }));
}

#[test]
fn antigravity_legacy_fallback_and_dual_settings_warning()
{
    let mut harness = Harness::new("1.20.0");
    let primary = harness.paths().antigravity_settings[0].host.clone();
    let legacy = harness.paths().antigravity_settings[1].host.clone();

    harness.write(
        &legacy,
        r#"{"gateway":{"enabled":true,"url":"https://legacy-gw.example","wireProtocol":"openai","apiKey":"sk-legacy-antigravity"}}"#,
    );
    let preview = harness.service.import_preview(&harness.config, &harness.target.id, ToolId::Antigravity).unwrap();
    assert_eq!(preview.mode, ProfileMode::ThirdParty);
    assert_eq!(preview.antigravity.as_ref().unwrap().url, "https://legacy-gw.example");

    let id = harness.add_profile(
        ToolId::Antigravity,
        "AG",
        ProfileMode::ThirdParty,
        antigravity_profile("https://new-gw.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &id, "sk-ag-secret");
    harness.apply(ToolId::Antigravity, &id, ApplyOptions::default());
    assert!(harness.read(&legacy).contains("https://new-gw.example"));
    assert!(!harness.io.exists(&primary));

    // When both primary and legacy files exist, status reports the dual-settings warning.
    harness.write(&primary, "{}");
    let status = harness.status(ToolId::Antigravity);
    assert!(status.warnings.iter().any(|w| w.contains("Both ") && w.contains(" exist; managing ")));
}

#[test]
fn corrupt_codex_and_claude_files_return_corrupt_and_block_force_override()
{
    let mut harness = Harness::new("2.0.0");
    let codex_config = harness.paths().codex_config.host.clone();
    let claude_settings = harness.paths().claude_settings.host.clone();
    let bad_toml = "not [ valid toml = =";
    let bad_json = "{ invalid json";
    harness.write(&codex_config, bad_toml);
    harness.write(&claude_settings, bad_json);

    let codex_id = harness.add_profile(ToolId::Codex, "Codex", ProfileMode::ThirdParty, codex_profile("https://codex.example/v1", None));
    harness.set_secret(ToolId::Codex, &codex_id, "sk-codex-corrupt");
    let claude_id = harness.add_profile(ToolId::ClaudeCode, "Claude", ProfileMode::ThirdParty, claude_profile("https://claude.example", None));
    harness.set_secret(ToolId::ClaudeCode, &claude_id, "sk-claude-corrupt");

    assert!(matches!(harness.status(ToolId::Codex).sync, SyncState::Corrupt { .. }));
    assert!(matches!(harness.status(ToolId::ClaudeCode).sync, SyncState::Corrupt { .. }));

    let force = ApplyOptions { force_override: true };
    let codex_err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Codex, &codex_id, force.clone())
        .unwrap_err();
    let claude_err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::ClaudeCode, &claude_id, force)
        .unwrap_err();
    assert!(matches!(codex_err, Error::CorruptNativeFile { .. }));
    assert!(matches!(claude_err, Error::CorruptNativeFile { .. }));
    assert_eq!(harness.read(&codex_config), bad_toml);
    assert_eq!(harness.read(&claude_settings), bad_json);
}
