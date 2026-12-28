mod common;

use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::config::ConfigStore;
use akmux_config::core::model::{Language, LinuxTitlebarStyle, ProfileMode, SyncState, ThemeModePreference, ToolId, UiSettings, WireProtocol};

use common::{antigravity_profile, catalog, codex_profile, Harness};

#[test]
fn v2_config_with_claude_code_loads_silently_and_preserves_codex_and_antigravity()
{
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(dir.path());
    let legacy_v2 = serde_json::json!({
        "schema_version": 1,
        "targets": [{
            "id": "native:local",
            "kind": "native",
            "display_name": "Linux Local",
            "home": "/home/alice",
            "os": "linux",
            "status": "ready",
            "tools": {
                "codex": {
                    "active_profile_id": "cdx-1",
                    "profiles": [{
                        "id": "cdx-1",
                        "name": "My Codex",
                        "mode": "third_party",
                        "credential_ref": "credential://native-local/codex/cdx-1",
                        "codex": { "base_url": "https://codex.example/v1" }
                    }]
                },
                "antigravity": {
                    "active_profile_id": "agy-1",
                    "profiles": [{
                        "id": "agy-1",
                        "name": "Official",
                        "mode": "official"
                    }]
                },
                "claude_code": {
                    "active_profile_id": "cc-legacy",
                    "profiles": [{
                        "id": "cc-legacy",
                        "name": "Legacy Claude",
                        "mode": "third_party",
                        "credential_ref": "credential://native-local/claude_code/cc-legacy",
                        "claude": { "base_url": "https://legacy-claude.example" }
                    }]
                }
            }
        }]
    });
    std::fs::write(store.config_path(), serde_json::to_vec_pretty(&legacy_v2).unwrap()).unwrap();

    let loaded = store.load().expect("legacy v2 config with claude_code must load silently");
    let target = loaded.target("native:local").unwrap();
    assert_eq!(target.tools.codex.active_profile_id.as_deref(), Some("cdx-1"));
    assert_eq!(target.tools.antigravity.active_profile_id.as_deref(), Some("agy-1"));
    assert!(target.tools.extra.contains_key("claude_code"), "unknown legacy field preserved without failing");

    store.save(&loaded).unwrap();
    let reloaded = store.load().unwrap();
    assert_eq!(reloaded.target("native:local").unwrap().tools.codex.profiles.len(), 1);
    assert_eq!(reloaded.target("native:local").unwrap().tools.antigravity.profiles.len(), 1);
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
    let legacy: UiSettings = serde_json::from_str(r#"{"language":"en","reduce_transparency":true}"#).unwrap();
    assert_eq!(legacy.language, Language::English);
    assert!(legacy.reduce_transparency);
    assert!(!legacy.reduce_motion);
    assert_eq!(legacy.theme, ThemeModePreference::System);
    assert_eq!(legacy.linux_titlebar, LinuxTitlebarStyle::Embedded);

    let updated = UiSettings {
        language: Language::ZhCn,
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
fn diagnostics_export_produces_valid_json_for_wsl_and_windows_paths()
{
    let mut harness = Harness::new("0.80.0");
    let win_profile = harness.add_profile(ToolId::Codex, "WinUser", ProfileMode::ThirdParty, codex_profile("https://provider.example/v1", None));
    harness.set_secret(ToolId::Codex, &win_profile, "sk-diag-secret-99999");
    let mut wsl_target = harness.target.clone();
    wsl_target.id = "wsl:Ubuntu".to_owned();
    wsl_target.kind = akmux_config::core::model::TargetKind::Wsl;
    wsl_target.home = "/home/wslalice".to_owned();
    wsl_target.set_detection(akmux_config::core::model::ToolDetection {
        tool: ToolId::Antigravity,
        installed: true,
        version: Some("1.10.0".to_owned()),
        executable: Some(r"C:\Users\winbob\AppData\Local\agy.exe".to_owned()),
        below_minimum: false,
        minimum_version: None,
        capability: akmux_config::core::model::CapabilityState::Supported,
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
