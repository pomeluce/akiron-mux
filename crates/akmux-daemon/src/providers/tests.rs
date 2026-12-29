use akmux_protocol::*;

use super::*;

#[test]
fn sqlite_provider_manager_persists_v2_fields_and_clears_secret_without_legacy_json()
{
    use base64::Engine;
    let dir = tempfile::tempdir().unwrap();
    let storage = crate::storage::DaemonStorage::open_in_memory().unwrap();
    let mgr = ProviderManager::open_for_host_with_storage("local", dir.path().to_path_buf(), storage, true).unwrap();
    let key_b64 = base64::engine::general_purpose::STANDARD.encode([0x42u8; 32]);
    mgr.unlock_vault(&key_b64).unwrap();

    mgr.save_profile(
        AgentKind::Codex,
        ProviderProfileDto {
            id: "gw-profile".into(),
            name: "Gateway".into(),
            mode: ProviderMode::ThirdParty,
            has_saved_secret: false,
            codex: Some(CodexProfileDto {
                base_url: "https://gateway.example.com/v1".into(),
                catalog: Some(CodexCatalogDto {
                    models: vec![CodexModelDto {
                        slug: "gpt-5.4".into(),
                        display_name: Some("GPT 5.4".into()),
                        description: Some("Flagship".into()),
                        context_window: Some(272_000),
                        max_context_window: Some(400_000),
                        effective_context_window_percent: Some(95),
                        default_reasoning_level: Some("high".into()),
                        supported_reasoning_levels: vec![CodexReasoningEffortDto {
                            effort: "high".into(),
                            description: "Deep".into(),
                        }],
                        input_modalities: vec!["text".into(), "image".into()],
                        truncation_mode: Some("tokens".into()),
                        truncation_limit: Some(12_000),
                        supports_parallel_tool_calls: Some(true),
                        support_verbosity: Some(true),
                        default_verbosity: Some("medium".into()),
                        supports_search_tool: Some(true),
                        is_default: true,
                    }],
                }),
            }),
            antigravity: None,
            pi: None,
            updated_at: None,
        },
        Some(TransientSecretPayload { value: "sk-test-secret".into() }),
        true,
    )
    .unwrap();

    let snaps = mgr.list_snapshots(false, |_| 0, |a| a == AgentKind::Codex).unwrap();
    let codex_snap = snaps.iter().find(|s| s.agent == AgentKind::Codex).unwrap();
    let saved = codex_snap.profiles.iter().find(|p| p.id == "gw-profile").unwrap();
    assert!(saved.has_saved_secret);
    let model = &saved.codex.as_ref().unwrap().catalog.as_ref().unwrap().models[0];
    assert_eq!(model.max_context_window, Some(400_000));
    assert_eq!(model.default_verbosity.as_deref(), Some("medium"));

    mgr.clear_secret(AgentKind::Codex, "gw-profile").unwrap();
    let snaps2 = mgr.list_snapshots(false, |_| 0, |a| a == AgentKind::Codex).unwrap();
    let codex_snap2 = snaps2.iter().find(|s| s.agent == AgentKind::Codex).unwrap();
    let loaded = codex_snap2.profiles.iter().find(|p| p.id == "gw-profile").unwrap();
    assert!(!loaded.has_saved_secret);
    assert!(!dir.path().join("config.json").exists());
}

#[test]
fn host_vault_auto_initializes_private_key_file_and_stays_locked_if_vault_exists_without_key()
{
    let dir = tempfile::tempdir().unwrap();
    let storage = crate::storage::DaemonStorage::open_in_memory().unwrap();
    let mgr = ProviderManager::open_for_host_with_storage("wsl-host", dir.path().to_path_buf(), storage.clone(), true).unwrap();
    let status = mgr.vault_status();
    assert_eq!(status.mode, HostVaultMode::HostVault);
    assert!(status.unlocked, "fresh headless host vault should auto-initialize vault.key and unlock");
    assert!(dir.path().join("vault.key").exists());

    mgr.save_browser_password_secret("pw-1", "s3cr3t").unwrap();
    assert!(dir.path().join("vault.enc").exists());

    // Reopening with the same directory reloads vault.key and decrypts stored secrets.
    let mgr_reopened = ProviderManager::open_for_host_with_storage("wsl-host", dir.path().to_path_buf(), storage.clone(), true).unwrap();
    assert!(mgr_reopened.vault_status().unlocked);
    assert_eq!(mgr_reopened.get_browser_password_secret("pw-1").unwrap(), "s3cr3t");

    // Removing vault.key while vault.enc already exists MUST fail closed (never overwrite key).
    std::fs::remove_file(dir.path().join("vault.key")).unwrap();
    let mgr_locked = ProviderManager::open_for_host_with_storage("wsl-host", dir.path().to_path_buf(), storage, true).unwrap();
    assert!(!mgr_locked.vault_status().unlocked);
    assert!(!dir.path().join("vault.key").exists());
}
