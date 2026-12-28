mod common;

use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::model::{ProfileMode, SyncState, TargetKind, ToolId};
use akmux_config::targets::io::TargetIo;
use akmux_config::targets::paths::TargetPaths;

use common::{catalog, codex_profile, Harness};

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
