mod common;

use std::path::Path;
use std::sync::Arc;

use akmux_config::adapters::AuthKind;
use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::config::ConfigStore;
use akmux_config::core::credentials::MemoryCredentialStore;
use akmux_config::core::model::{AntigravityProfile, AppConfig, CapabilityState, ProfileMode, SyncState, TargetKind, ToolId, WireProtocol};
use akmux_config::core::service::{blank_profile, AkmuxService};
use akmux_config::core::Error;
use akmux_config::targets::io::{MemoryTargetIo, TargetIo};
use akmux_config::targets::paths::TargetPaths;

use common::{antigravity_profile, test_target, Harness, SuccessRunner};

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
            .join(akmux_config::core::model::slug(&harness.target.id))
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
fn antigravity_detects_official_login_from_credential_user_scope_and_oauth_token()
{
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

    let mut profile_a = blank_profile(ToolId::Antigravity, "A provider", ProfileMode::ThirdParty);
    profile_a.antigravity = Some(AntigravityProfile {
        url: "https://a.example".to_owned(),
        wire_protocol: WireProtocol::Genai,
        extra: Default::default(),
    });
    let profile_a = service.save_profile(&mut config, "native:a", ToolId::Antigravity, profile_a, true).unwrap();
    service.set_secret(&config, "native:a", ToolId::Antigravity, &profile_a.id, "sk-target-a-123456").unwrap();

    let mut profile_b = blank_profile(ToolId::Antigravity, "B provider", ProfileMode::ThirdParty);
    profile_b.antigravity = Some(AntigravityProfile {
        url: "https://b.example".to_owned(),
        wire_protocol: WireProtocol::Openai,
        extra: Default::default(),
    });
    let profile_b = service.save_profile(&mut config, "native:b", ToolId::Antigravity, profile_b, true).unwrap();
    service.set_secret(&config, "native:b", ToolId::Antigravity, &profile_b.id, "sk-target-b-123456").unwrap();

    service
        .apply_profile(&mut config, "native:a", ToolId::Antigravity, &profile_a.id, ApplyOptions::default())
        .unwrap();
    service
        .apply_profile(&mut config, "native:b", ToolId::Antigravity, &profile_b.id, ApplyOptions::default())
        .unwrap();

    let a_path = TargetPaths::new(&config.targets[0]).antigravity_settings[0].host.clone();
    let b_path = TargetPaths::new(&config.targets[1]).antigravity_settings[0].host.clone();
    let a_settings: serde_json::Value = serde_json::from_str(&String::from_utf8(io.read(&a_path).unwrap().unwrap()).unwrap()).unwrap();
    let b_settings: serde_json::Value = serde_json::from_str(&String::from_utf8(io.read(&b_path).unwrap().unwrap()).unwrap()).unwrap();
    assert_eq!(a_settings["gateway"]["url"], "https://a.example");
    assert_eq!(a_settings["gateway"]["apiKey"], "sk-target-a-123456");
    assert_eq!(b_settings["gateway"]["url"], "https://b.example");
    assert_eq!(b_settings["gateway"]["apiKey"], "sk-target-b-123456");
}

#[test]
fn native_missing_status_when_previously_applied_file_is_deleted()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let id = harness.add_profile(
        ToolId::Antigravity,
        "Antigravity",
        ProfileMode::ThirdParty,
        antigravity_profile("https://agy.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &id, "sk-agy-missing");
    harness.apply(ToolId::Antigravity, &id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::Antigravity).sync, SyncState::InSync);

    harness.io.remove(&settings_path).unwrap();
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::NativeMissing { .. }));
}
