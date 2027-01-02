use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use super::{decode_key, CredentialError, CredentialStore, SecretString};
use crate::core::files;

pub(super) const VAULT_MAGIC: &[u8; 8] = b"AKMUXV1\n";
const VAULT_AAD: &[u8] = b"akmux-host-vault/v1";

/// File-backed AES-256-GCM encrypted Host Vault (`vault.enc`) used by `akmuxd`
/// on headless Linux and WSL2 Hosts where an interactive OS keyring is absent.
///
/// Strictly fail-closed: every operation fails with `CredentialError::Unavailable`
/// until unlocked with a valid 32-byte master key.
#[derive(Clone)]
pub struct HostVaultCredentialStore
{
    path: PathBuf,
    state: Arc<Mutex<HostVaultState>>,
}

struct HostVaultState
{
    key: Option<Zeroizing<[u8; 32]>>,
}

impl fmt::Debug for HostVaultCredentialStore
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter
            .debug_struct("HostVaultCredentialStore")
            .field("path", &self.path)
            .field("unlocked", &self.is_unlocked())
            .finish()
    }
}

impl HostVaultCredentialStore
{
    pub fn new(path: impl Into<PathBuf>) -> Self
    {
        Self {
            path: path.into(),
            state: Arc::new(Mutex::new(HostVaultState { key: None })),
        }
    }

    pub fn path(&self) -> &Path
    {
        &self.path
    }

    pub fn is_unlocked(&self) -> bool
    {
        self.state.lock().map(|guard| guard.key.is_some()).unwrap_or(false)
    }

    pub fn unlock_with_key(&self, key: Zeroizing<[u8; 32]>) -> std::result::Result<(), CredentialError>
    {
        let mut guard = self.state.lock().map_err(|_| CredentialError::Backend("host vault lock poisoned".to_owned()))?;
        // Verify key can decrypt an existing vault before accepting unlock.
        if self.path.exists() {
            let _ = self.read_map_with_key(&key)?;
        }
        guard.key = Some(key);
        Ok(())
    }

    pub fn unlock_from_base64(&self, encoded: &str) -> std::result::Result<(), CredentialError>
    {
        let key = decode_key(encoded.trim()).map_err(|e| CredentialError::Backend(e.to_string()))?;
        self.unlock_with_key(key)
    }

    pub fn unlock_from_key_file(&self, key_file: &Path) -> std::result::Result<(), CredentialError>
    {
        let meta = std::fs::symlink_metadata(key_file).map_err(|e| CredentialError::Unavailable(format!("cannot read vault key file: {e}")))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(CredentialError::Unavailable("vault key file must be a regular non-symlink file".to_owned()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = meta.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                return Err(CredentialError::Unavailable(format!(
                    "vault key file permissions ({mode:04o}) are too permissive; expected 0600"
                )));
            }
        }
        let bytes = files::read_optional_limited(key_file, 4096)
            .map_err(|e| CredentialError::Unavailable(format!("cannot read vault key file: {e}")))?
            .ok_or_else(|| CredentialError::Unavailable("vault key file does not exist".to_owned()))?;
        let raw = Zeroizing::new(String::from_utf8(bytes).map_err(|_| CredentialError::Unavailable("vault key file is not valid UTF-8".to_owned()))?);
        self.unlock_from_base64(&raw)
    }

    pub fn lock(&self)
    {
        if let Ok(mut guard) = self.state.lock() {
            guard.key = None;
        }
    }

    fn lock_state(&self) -> std::result::Result<std::sync::MutexGuard<'_, HostVaultState>, CredentialError>
    {
        self.state.lock().map_err(|_| CredentialError::Backend("host vault lock poisoned".to_owned()))
    }

    fn key_from_guard(guard: &HostVaultState) -> std::result::Result<[u8; 32], CredentialError>
    {
        guard
            .key
            .as_deref()
            .copied()
            .ok_or_else(|| CredentialError::Unavailable("Host Vault is locked; unlock via AKMUX_VAULT_KEY_FILE or the UnlockHostVault RPC".to_owned()))
    }

    fn read_map_with_key(&self, key: &[u8; 32]) -> std::result::Result<BTreeMap<String, Zeroizing<String>>, CredentialError>
    {
        if files::is_symlink(&self.path) {
            return Err(CredentialError::Backend("host vault path must not be a symbolic link".to_owned()));
        }
        let Some(raw) = files::read_optional(&self.path).map_err(|e| CredentialError::Backend(format!("could not read host vault: {e}")))? else {
            return Ok(BTreeMap::new());
        };
        if raw.len() < VAULT_MAGIC.len() + 12 || &raw[..VAULT_MAGIC.len()] != VAULT_MAGIC {
            return Err(CredentialError::Backend("host vault file header is invalid or corrupt".to_owned()));
        }
        let nonce_start = VAULT_MAGIC.len();
        let nonce_end = nonce_start + 12;
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| CredentialError::Backend(format!("vault cipher init failed: {e}")))?;
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    Nonce::from_slice(&raw[nonce_start..nonce_end]),
                    Payload {
                        msg: &raw[nonce_end..],
                        aad: VAULT_AAD,
                    },
                )
                .map_err(|_| CredentialError::Backend("host vault decryption failed (wrong key or tampered data)".to_owned()))?,
        );
        let decoded: BTreeMap<String, String> = serde_json::from_slice(&plaintext).map_err(|e| CredentialError::Backend(format!("host vault payload corrupt: {e}")))?;
        Ok(decoded.into_iter().map(|(k, v)| (k, Zeroizing::new(v))).collect())
    }

    fn write_map_with_key(&self, key: &[u8; 32], map: &BTreeMap<String, Zeroizing<String>>) -> std::result::Result<(), CredentialError>
    {
        let serializable: BTreeMap<&str, &str> = map.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let plaintext = Zeroizing::new(serde_json::to_vec(&serializable).map_err(|e| CredentialError::Backend(format!("vault encode failed: {e}")))?);
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| CredentialError::Backend(format!("vault cipher init failed: {e}")))?;
        let mut nonce = [0u8; 12];
        getrandom::getrandom(&mut nonce).map_err(|e| CredentialError::Backend(format!("OS random failed: {e}")))?;
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: &plaintext, aad: VAULT_AAD })
            .map_err(|_| CredentialError::Backend("host vault encryption failed".to_owned()))?;
        let mut out = Vec::with_capacity(VAULT_MAGIC.len() + 12 + ciphertext.len());
        out.extend_from_slice(VAULT_MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ciphertext);
        if let Some(parent) = self.path.parent() {
            files::ensure_dir(parent, true).map_err(|e| CredentialError::Backend(e.to_string()))?;
        }
        files::write_atomic_internal(&self.path, &out, true).map_err(|e| CredentialError::Backend(e.to_string()))?;
        Ok(())
    }
}

impl CredentialStore for HostVaultCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        let guard = self.lock_state()?;
        Self::key_from_guard(&guard).map(|_| ())
    }

    fn set(&self, reference: &str, secret: &str) -> std::result::Result<(), CredentialError>
    {
        // Hold vault state mutex across full read-modify-write so concurrent writers cannot lose updates (`D5`).
        let guard = self.lock_state()?;
        let key = Zeroizing::new(Self::key_from_guard(&guard)?);
        let mut map = self.read_map_with_key(&key)?;
        map.insert(reference.to_owned(), Zeroizing::new(secret.to_owned()));
        self.write_map_with_key(&key, &map)
    }

    fn get(&self, reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        let guard = self.lock_state()?;
        let key = Zeroizing::new(Self::key_from_guard(&guard)?);
        let map = self.read_map_with_key(&key)?;
        Ok(map.get(reference).map(|v| SecretString::new(v.as_str().to_owned())))
    }

    fn delete(&self, reference: &str) -> std::result::Result<(), CredentialError>
    {
        let guard = self.lock_state()?;
        let key = Zeroizing::new(Self::key_from_guard(&guard)?);
        let mut map = self.read_map_with_key(&key)?;
        if map.remove(reference).is_some() {
            self.write_map_with_key(&key, &map)?;
        }
        Ok(())
    }
}

/// Ephemeral in-memory overlay used for Client-Brokered Apply so a remote Host
/// can materialize native `0600` config files without persisting the third-party
/// API key in remote credential storage.
#[derive(Clone)]
pub struct OverlayCredentialStore
{
    base: Arc<dyn CredentialStore>,
    transient_ref: String,
    transient_secret: SecretString,
}

impl OverlayCredentialStore
{
    pub fn new(base: Arc<dyn CredentialStore>, reference: impl Into<String>, secret: SecretString) -> Self
    {
        Self {
            base,
            transient_ref: reference.into(),
            transient_secret: secret,
        }
    }
}

impl CredentialStore for OverlayCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        Ok(())
    }

    fn set(&self, reference: &str, secret: &str) -> std::result::Result<(), CredentialError>
    {
        self.base.set(reference, secret)
    }

    fn get(&self, reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        if reference == self.transient_ref {
            return Ok(Some(self.transient_secret.clone()));
        }
        self.base.get(reference)
    }

    fn delete(&self, reference: &str) -> std::result::Result<(), CredentialError>
    {
        self.base.delete(reference)
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::core::credentials::random_key;

    #[test]
    fn host_vault_serializes_concurrent_writes_without_lost_updates()
    {
        let dir = tempfile::tempdir().unwrap();
        let store = HostVaultCredentialStore::new(dir.path().join("vault.enc"));
        let key = random_key().unwrap();
        store.unlock_with_key(key).unwrap();

        let mut handles = Vec::new();
        for t in 0..6 {
            let s = store.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..5 {
                    s.set(&format!("k-{t}-{i}"), &format!("val-{t}-{i}")).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        for t in 0..6 {
            for i in 0..5 {
                let got = store.get(&format!("k-{t}-{i}")).unwrap().unwrap();
                assert_eq!(got.expose(), format!("val-{t}-{i}"));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn unlock_from_key_file_rejects_symlinks_and_group_readable_permissions()
    {
        use std::os::unix::fs::{symlink, PermissionsExt};

        use crate::core::credentials::encode_key;

        let dir = tempfile::tempdir().unwrap();
        let key = random_key().unwrap();
        let encoded = encode_key(&key);
        let key_path = dir.path().join("vault.key");
        std::fs::write(&key_path, &encoded).unwrap();
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let store = HostVaultCredentialStore::new(dir.path().join("vault.enc"));
        assert!(store.unlock_from_key_file(&key_path).is_err());

        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link_path = dir.path().join("vault.key.link");
        symlink(&key_path, &link_path).unwrap();
        assert!(store.unlock_from_key_file(&link_path).is_err());

        store.unlock_from_key_file(&key_path).unwrap();
        assert!(store.is_unlocked());
    }
}
