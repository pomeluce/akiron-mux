use super::*;
use crate::core::credentials::{CredentialError, MemoryCredentialStore, SecretString};

struct FailingCredentialStore;

impl CredentialStore for FailingCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }

    fn set(&self, _reference: &str, _secret: &str) -> std::result::Result<(), CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }

    fn get(&self, _reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }

    fn delete(&self, _reference: &str) -> std::result::Result<(), CredentialError>
    {
        Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
    }
}

fn manager(dir: &Path) -> BackupManager
{
    BackupManager::new(dir, Arc::new(MemoryCredentialStore::new())).with_retention(2)
}

#[test]
fn secret_backup_is_encrypted_and_restores()
{
    let dir = tempfile::tempdir().unwrap();
    let manager = manager(dir.path());
    let record = manager
        .create(
            "wsl:Ubuntu",
            ToolId::Codex,
            "apply",
            vec![BackupFileInput {
                logical_name: "auth".to_owned(),
                original_native_path: "/home/dev/.codex/auth.json".to_owned(),
                contents: br#"{"OPENAI_API_KEY":"sk-test-secret"}"#.to_vec(),
                contains_secret: true,
                classification: Some("third_party_auth".to_owned()),
            }],
        )
        .unwrap();
    assert!(record.contains_secrets);
    let file = record.file("auth").unwrap();
    assert!(file.encrypted);
    let raw = std::fs::read(dir.path().join(&record.id).join("wsl-Ubuntu").join("codex").join("files").join(&file.file_name)).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("sk-test-secret"));
    let restored = manager.read_file(&record, "auth").unwrap();
    assert_eq!(restored, br#"{"OPENAI_API_KEY":"sk-test-secret"}"#);
    let meta = std::fs::read_to_string(dir.path().join(&record.id).join("wsl-Ubuntu").join("codex").join("meta.json")).unwrap();
    assert!(!meta.contains("sk-test-secret"));
}

#[test]
fn retention_keeps_locked_and_latest()
{
    let dir = tempfile::tempdir().unwrap();
    let manager = manager(dir.path());
    let mut records = Vec::new();
    let first = manager
        .create(
            "native:local",
            ToolId::Antigravity,
            "apply",
            vec![BackupFileInput {
                logical_name: "settings".to_owned(),
                original_native_path: "/home/dev/.antigravity/settings.json".to_owned(),
                contents: b"{\"index\":0}".to_vec(),
                contains_secret: false,
                classification: None,
            }],
        )
        .unwrap();
    manager.set_locked("native:local", ToolId::Antigravity, &first.id, true).unwrap();
    records.push(first);
    for index in 1..4 {
        records.push(
            manager
                .create(
                    "native:local",
                    ToolId::Antigravity,
                    "apply",
                    vec![BackupFileInput {
                        logical_name: "settings".to_owned(),
                        original_native_path: "/home/dev/.antigravity/settings.json".to_owned(),
                        contents: format!("{{\"index\":{index}}}").into_bytes(),
                        contains_secret: false,
                        classification: None,
                    }],
                )
                .unwrap(),
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let listed = manager.list("native:local", ToolId::Antigravity).unwrap();
    assert_eq!(listed.len(), 3);
    assert!(listed.iter().any(|record| record.id == records[0].id));
    assert!(!listed.iter().any(|record| record.id == records[1].id));
}

#[test]
fn rejects_mismatched_target_or_tool()
{
    let dir = tempfile::tempdir().unwrap();
    let manager = manager(dir.path());
    let record = manager
        .create(
            "native:local",
            ToolId::Codex,
            "apply",
            vec![BackupFileInput {
                logical_name: "config".to_owned(),
                original_native_path: "/tmp/config.toml".to_owned(),
                contents: b"model_provider = \"akmux\"\n".to_vec(),
                contains_secret: false,
                classification: None,
            }],
        )
        .unwrap();
    assert!(manager.load("native:local", ToolId::Antigravity, &record.id).is_err());
}

#[test]
fn rejects_path_traversal_in_backup_file_name_and_scopes_prune()
{
    let dir = tempfile::tempdir().unwrap();
    let manager = manager(dir.path());
    let mut record = manager
        .create(
            "native:local",
            ToolId::Codex,
            "apply",
            vec![BackupFileInput {
                logical_name: "config".to_owned(),
                original_native_path: "/tmp/config.toml".to_owned(),
                contents: b"model_provider = \"akmux\"\n".to_vec(),
                contains_secret: false,
                classification: None,
            }],
        )
        .unwrap();
    record.files[0].file_name = "../../evil".to_owned();
    assert!(manager.read_file(&record, "config").is_err());

    assert!(manager.load("native:local", ToolId::Codex, "../evil").is_err());

    // Creating backups for Antigravity must not be pruned by Codex retention on native:local.
    let agy_rec = manager
        .create(
            "native:local",
            ToolId::Antigravity,
            "apply",
            vec![BackupFileInput {
                logical_name: "settings".to_owned(),
                original_native_path: "/tmp/settings.json".to_owned(),
                contents: b"{}".to_vec(),
                contains_secret: false,
                classification: None,
            }],
        )
        .unwrap();
    for _ in 0..3 {
        manager
            .create(
                "native:local",
                ToolId::Codex,
                "apply",
                vec![BackupFileInput {
                    logical_name: "config".to_owned(),
                    original_native_path: "/tmp/config.toml".to_owned(),
                    contents: b"model_provider = \"akmux\"\n".to_vec(),
                    contains_secret: false,
                    classification: None,
                }],
            )
            .unwrap();
    }
    assert!(manager.load("native:local", ToolId::Antigravity, &agy_rec.id).is_ok());
}

#[test]
fn missing_key_on_read_fails_without_writing_new_key_and_detects_tampering()
{
    let dir = tempfile::tempdir().unwrap();
    let creds = Arc::new(MemoryCredentialStore::new());
    let manager = BackupManager::new(dir.path(), creds.clone());
    let record = manager
        .create(
            "native:local",
            ToolId::Codex,
            "apply",
            vec![BackupFileInput {
                logical_name: "auth".to_owned(),
                original_native_path: "/home/dev/.codex/auth.json".to_owned(),
                contents: br#"{"OPENAI_API_KEY":"sk-secret"}"#.to_vec(),
                contains_secret: true,
                classification: Some("third_party_auth".to_owned()),
            }],
        )
        .unwrap();

    // Missing key during read must fail and MUST NOT synthesize a replacement key.
    creds.delete(BACKUP_KEY_REFERENCE).unwrap();
    assert!(matches!(manager.read_file(&record, "auth"), Err(Error::SecretBackupUnavailable(_))));
    assert!(creds.get(BACKUP_KEY_REFERENCE).unwrap().is_none());

    // Wrong key / tampered ciphertext fails.
    creds.set(BACKUP_KEY_REFERENCE, &encode_key(&random_key().unwrap())).unwrap();
    assert!(manager.read_file(&record, "auth").is_err());

    // Plaintext metadata tampering also fails checksum verification.
    let mut altered = record.clone();
    altered.id = format!("{}-tampered", record.id);
    assert!(manager.read_file(&altered, "auth").is_err());
}

#[test]
fn secret_backup_cleans_up_partial_dir_when_credential_store_unavailable()
{
    let dir = tempfile::tempdir().unwrap();
    let manager = BackupManager::new(dir.path(), Arc::new(FailingCredentialStore));
    let err = manager
        .create(
            "native:local",
            ToolId::Codex,
            "apply",
            vec![BackupFileInput {
                logical_name: "auth".to_owned(),
                original_native_path: "/home/dev/.codex/auth.json".to_owned(),
                contents: br#"{"OPENAI_API_KEY":"sk-fail-test"}"#.to_vec(),
                contains_secret: true,
                classification: Some("third_party_auth".to_owned()),
            }],
        )
        .unwrap_err();
    assert!(matches!(err, Error::SecretBackupUnavailable(_)));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(manager.list("native:local", ToolId::Codex).unwrap().is_empty());
}
