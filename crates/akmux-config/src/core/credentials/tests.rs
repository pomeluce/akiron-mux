use super::vault::VAULT_MAGIC;
use super::*;

#[test]
fn host_vault_is_fail_closed_and_encrypts_at_rest()
{
    let dir = tempfile::tempdir().unwrap();
    let vault_path = dir.path().join("vault.enc");
    let vault = HostVaultCredentialStore::new(&vault_path);

    // Locked vault must fail closed on every operation
    assert!(!vault.is_unlocked());
    assert!(matches!(vault.availability(), Err(CredentialError::Unavailable(_))));
    assert!(matches!(vault.set("credential://h/codex/p1", "sk-secret"), Err(CredentialError::Unavailable(_))));
    assert!(matches!(vault.get("credential://h/codex/p1"), Err(CredentialError::Unavailable(_))));

    // Unlock with 32-byte key
    let key = random_key().unwrap();
    let encoded = encode_key(&key);
    vault.unlock_from_base64(&encoded).unwrap();
    assert!(vault.is_unlocked());
    vault.set("credential://h/codex/p1", "sk-vault-top-secret-999").unwrap();

    // Ciphertext on disk must not contain plaintext
    let disk_bytes = std::fs::read(&vault_path).unwrap();
    assert!(disk_bytes.starts_with(VAULT_MAGIC));
    assert!(!String::from_utf8_lossy(&disk_bytes).contains("sk-vault-top-secret-999"));

    // Fresh instance with wrong key fails to unlock
    let wrong_vault = HostVaultCredentialStore::new(&vault_path);
    let wrong_key = encode_key(&random_key().unwrap());
    assert!(wrong_vault.unlock_from_base64(&wrong_key).is_err());

    // Fresh instance with correct key reads back the secret
    let reopened = HostVaultCredentialStore::new(&vault_path);
    reopened.unlock_from_base64(&encoded).unwrap();
    assert_eq!(reopened.get("credential://h/codex/p1").unwrap().unwrap().expose(), "sk-vault-top-secret-999");

    // Delete removes entry
    reopened.delete("credential://h/codex/p1").unwrap();
    assert!(reopened.get("credential://h/codex/p1").unwrap().is_none());
}

#[test]
fn overlay_store_supplies_transient_secret_without_writing_base()
{
    let base = Arc::new(MemoryCredentialStore::new());
    let overlay = OverlayCredentialStore::new(base.clone(), "credential://h/codex/p1", SecretString::new("sk-ephemeral"));
    assert_eq!(overlay.get("credential://h/codex/p1").unwrap().unwrap().expose(), "sk-ephemeral");
    assert!(base.get("credential://h/codex/p1").unwrap().is_none());
}
