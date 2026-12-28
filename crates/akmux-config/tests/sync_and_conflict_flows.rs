mod common;

use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::model::{ProfileMode, SyncState, ToolId, WireProtocol};
use akmux_config::core::Error;

use common::{antigravity_profile, codex_profile, Harness};

#[test]
fn external_changes_are_classified_and_preserved()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Provider",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-agy-secret-123456");
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["note"] = serde_json::json!("user note");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::ExternalUnmanagedChange { .. }));
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["note"], "user note");

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["gateway"]["url"] = serde_json::json!("https://changed.example");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::ExternalManagedConflict { .. }));
    let error = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, &profile_id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(error, Error::ExternalConflict { .. }));
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions { force_override: true });
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["gateway"]["url"], "https://gateway.example");
    assert_eq!(settings["note"], "user note");
}

#[test]
fn external_key_change_is_a_managed_conflict()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Provider",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-agy-secret-123456");
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["gateway"]["apiKey"] = serde_json::json!("sk-changed-externally-123456");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::ExternalManagedConflict { .. }));
    let error = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, &profile_id, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(error, Error::ExternalConflict { .. }));
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions { force_override: true });
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["gateway"]["apiKey"], "sk-agy-secret-123456");
}

#[test]
fn editing_active_profile_or_key_transitions_in_sync_to_out_of_sync()
{
    let mut harness = Harness::new("1.20.0");
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Provider",
        ProfileMode::ThirdParty,
        antigravity_profile("https://one.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-agy-first-123456");
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::Antigravity).sync, SyncState::InSync);

    let mut edited = harness
        .config
        .target(&harness.target.id)
        .unwrap()
        .tool(ToolId::Antigravity)
        .profile(&profile_id)
        .unwrap()
        .clone();
    edited.antigravity.as_mut().unwrap().url = "https://two.example".to_owned();
    harness
        .service
        .save_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, edited, true)
        .unwrap();
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::OutOfSync { .. }));

    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());
    assert_eq!(harness.status(ToolId::Antigravity).sync, SyncState::InSync);

    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-agy-second-123456");
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::OutOfSync { .. }));
}

#[test]
fn switching_profiles_does_not_mask_external_managed_conflict()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let p1 = harness.add_profile(
        ToolId::Antigravity,
        "One",
        ProfileMode::ThirdParty,
        antigravity_profile("https://one.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &p1, "sk-one-123456");
    harness.apply(ToolId::Antigravity, &p1, ApplyOptions::default());

    let p2 = harness.add_profile(
        ToolId::Antigravity,
        "Two",
        ProfileMode::ThirdParty,
        antigravity_profile("https://two.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &p2, "sk-two-123456");

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["gateway"]["url"] = serde_json::json!("https://tampered.example");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());

    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::ExternalManagedConflict { .. }));
    let err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, &p2, ApplyOptions::default())
        .unwrap_err();
    assert!(matches!(err, Error::ExternalConflict { .. }));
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
fn corrupt_codex_and_antigravity_files_return_corrupt_and_block_force_override()
{
    let mut harness = Harness::new("1.20.0");
    let codex_config = harness.paths().codex_config.host.clone();
    let agy_settings = harness.paths().antigravity_settings[0].host.clone();
    let bad_toml = "not [ valid toml = =";
    let bad_json = "{ invalid json";
    harness.write(&codex_config, bad_toml);
    harness.write(&agy_settings, bad_json);

    let codex_id = harness.add_profile(ToolId::Codex, "Codex", ProfileMode::ThirdParty, codex_profile("https://codex.example/v1", None));
    harness.set_secret(ToolId::Codex, &codex_id, "sk-codex-corrupt");
    let agy_id = harness.add_profile(
        ToolId::Antigravity,
        "Antigravity",
        ProfileMode::ThirdParty,
        antigravity_profile("https://agy.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &agy_id, "sk-agy-corrupt");

    assert!(matches!(harness.status(ToolId::Codex).sync, SyncState::Corrupt { .. }));
    assert!(matches!(harness.status(ToolId::Antigravity).sync, SyncState::Corrupt { .. }));

    let force = ApplyOptions { force_override: true };
    let codex_err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Codex, &codex_id, force.clone())
        .unwrap_err();
    let agy_err = harness
        .service
        .apply_profile(&mut harness.config, &harness.target.id, ToolId::Antigravity, &agy_id, force)
        .unwrap_err();
    assert!(matches!(codex_err, Error::CorruptNativeFile { .. }));
    assert!(matches!(agy_err, Error::CorruptNativeFile { .. }));
    assert_eq!(harness.read(&codex_config), bad_toml);
    assert_eq!(harness.read(&agy_settings), bad_json);
}

#[test]
fn preview_profile_redacts_secrets_and_reports_live_drift()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let active_id = harness.add_profile(
        ToolId::Antigravity,
        "Active",
        ProfileMode::ThirdParty,
        antigravity_profile("https://one.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &active_id, "sk-secret-preview-12345");
    harness.apply(ToolId::Antigravity, &active_id, ApplyOptions::default());

    let next_id = harness.add_profile(
        ToolId::Antigravity,
        "Next",
        ProfileMode::ThirdParty,
        antigravity_profile("https://two.example", WireProtocol::Openai),
    );
    harness.set_secret(ToolId::Antigravity, &next_id, "sk-other-preview-99999");

    let mut settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    settings["gateway"]["url"] = serde_json::json!("https://tampered.example");
    harness.write(&settings_path, &serde_json::to_string_pretty(&settings).unwrap());

    let preview = harness.service.preview_profile(&harness.config, &harness.target.id, ToolId::Antigravity, &next_id).unwrap();
    assert!(matches!(preview.sync, SyncState::ExternalManagedConflict { .. }));
    assert!(!preview.managed_changes.is_empty());
    let debug_repr = format!("{preview:?}");
    assert!(!debug_repr.contains("sk-secret-preview-12345"));
    assert!(!debug_repr.contains("sk-other-preview-99999"));
}
