mod common;

use std::sync::Arc;

use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::backup::BACKUP_KEY_REFERENCE;
use akmux_config::core::config::ConfigStore;
use akmux_config::core::credentials::{CredentialError, CredentialStore, MemoryCredentialStore, SecretString};
use akmux_config::core::model::{AppConfig, ProfileMode, TargetKind, ToolId, WireProtocol};
use akmux_config::core::service::{blank_profile, AkmuxService};
use akmux_config::core::Error;
use akmux_config::targets::io::{MemoryTargetIo, TargetIo};
use akmux_config::targets::paths::TargetPaths;

use common::{antigravity_profile, catalog, codex_profile, test_target, Harness, SuccessRunner};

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
fn restore_backup_reverts_native_file_and_records_sentinel()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    let original = r#"{"theme":"dark"}"#;
    harness.write(&settings_path, original);
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Provider",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-agy-secret-123456");
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());

    let backups = harness.service.backup_list(&harness.target.id, ToolId::Antigravity).unwrap();
    assert_eq!(backups.len(), 1);
    let restored = harness
        .service
        .restore_backup(&mut harness.config, &harness.target.id, ToolId::Antigravity, &backups[0].id)
        .unwrap();
    assert_eq!(restored.backup_id, backups[0].id);
    let settings: serde_json::Value = serde_json::from_str(&harness.read(&settings_path)).unwrap();
    assert_eq!(settings["theme"], "dark");
    assert!(settings.get("gateway").is_none());
    let applied = harness.config.target(&harness.target.id).unwrap().tool(ToolId::Antigravity).applied.as_ref().unwrap();
    assert!(applied.profile_id.starts_with("restored:"));
    assert_eq!(harness.status(ToolId::Antigravity).sync.label_key(), "sync.out_of_sync");
}

#[test]
fn restore_backup_rejects_tampered_original_path()
{
    let mut harness = Harness::new("1.20.0");
    let settings_path = harness.paths().antigravity_settings[0].host.clone();
    harness.write(&settings_path, r#"{}"#);
    let profile_id = harness.add_profile(
        ToolId::Antigravity,
        "Provider",
        ProfileMode::ThirdParty,
        antigravity_profile("https://gateway.example", WireProtocol::Genai),
    );
    harness.set_secret(ToolId::Antigravity, &profile_id, "sk-agy-secret-123456");
    harness.apply(ToolId::Antigravity, &profile_id, ApplyOptions::default());

    let backups = harness.service.backup_list(&harness.target.id, ToolId::Antigravity).unwrap();
    let meta_path = harness
        .service
        .store()
        .backups_dir()
        .join(&backups[0].id)
        .join(akmux_config::core::model::slug(&harness.target.id))
        .join("antigravity")
        .join("meta.json");
    let mut record: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
    record["files"][0]["original_path"] = serde_json::json!("/etc/passwd");
    std::fs::write(&meta_path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();

    let err = harness
        .service
        .restore_backup(&mut harness.config, &harness.target.id, ToolId::Antigravity, &backups[0].id)
        .unwrap_err();
    assert!(matches!(err, Error::BackupMismatch(_)), "got {err}");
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
fn apply_all_for_target_isolates_per_tool_failures()
{
    let mut harness = Harness::new("1.20.0");
    let codex_id = harness.add_profile(ToolId::Codex, "CodexTP", ProfileMode::ThirdParty, codex_profile("https://codex.example/v1", None));
    harness.set_secret(ToolId::Codex, &codex_id, "sk-codex-isolate-ok");

    harness.add_profile(
        ToolId::Antigravity,
        "AgyMissingKey",
        ProfileMode::ThirdParty,
        antigravity_profile("https://agy.example", WireProtocol::Genai),
    );

    let results = harness.service.apply_all_for_target(&mut harness.config, &harness.target.id, ApplyOptions::default());
    let codex_res = results.iter().find(|r| r.tool == ToolId::Codex).unwrap();
    let agy_res = results.iter().find(|r| r.tool == ToolId::Antigravity).unwrap();
    assert!(codex_res.result.is_ok());
    assert!(matches!(agy_res.result, Err(Error::MissingCredential(_))));
    assert!(harness.read(&harness.paths().codex_auth.host).contains("sk-codex-isolate-ok"));
}
